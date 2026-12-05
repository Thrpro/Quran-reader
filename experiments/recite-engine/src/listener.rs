//! Streaming phoneme listener: log-mel features, the streaming Zipformer CTC
//! model one window at a time, then a greedy CTC decode into timed phonemes.
use crate::fbank::{Fbank, MELS};
use ort::{
    session::{Session, builder::GraphOptimizationLevel},
    value::{DynValue, Tensor},
};
use serde::Deserialize;
use std::path::Path;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Deserialize, Clone)]
pub struct StateSpec {
    pub name: String,
    pub shape: Vec<usize>,
    pub dtype: String,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub tokens: String,
    pub sample_rate: u32,
    pub frame_ms: u32,
    pub window: usize,
    pub shift: usize,
    pub states: Vec<StateSpec>,
}

/// One decoded phoneme. Frames are model output frames (`frame_ms` each).
#[derive(Clone, Copy, Debug)]
pub struct Phoneme {
    /// Token id, 1-based into the inventory (0 is the CTC blank, never emitted).
    pub id: u8,
    pub start: u32,
    pub end: u32,
    /// Highest posterior the token reached during its run.
    pub conf: f32,
}

/// Output classes of the listener model: the CTC blank and 42 phonemes.
pub const VOCAB: usize = 43;

/// What the listener noticed in one output frame, beyond the phonemes.
#[derive(Clone, Copy, Debug)]
pub struct Activity {
    /// Sound clearly above the room's background level.
    pub voiced: bool,
    /// How strongly the model sensed speech it could not commit to a phoneme:
    /// the probability it gave to "some phoneme" in a frame it left blank.
    pub doubt: f32,
    /// The model's log-probability of every class in this frame.
    pub logp: [f32; VOCAB],
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            voiced: false,
            doubt: 0.0,
            logp: [0.0; VOCAB],
        }
    }
}

pub struct Listener {
    session: Session,
    manifest: Manifest,
    fbank: Fbank,
    states: Vec<DynValue>,
    feats: Vec<f32>,
    consumed: usize,
    fbank_frames: usize,
    out_frames: u32,
    prev: usize,
    open: Option<Phoneme>,
    carried: bool,
    /// Per feature frame (10 ms): is someone speaking?
    speech: Vec<bool>,
    /// Per output frame (40 ms): is someone speaking?
    voiced: Vec<Activity>,
    /// Model doubt for output frames not yet paired with a voice level.
    doubts: Vec<f32>,
    /// Log-probabilities for output frames not yet paired with a voice level.
    rows: Vec<[f32; VOCAB]>,
    /// Slowly adapting estimate of the room's background level.
    floor: f32,
}

fn zero_state(spec: &StateSpec) -> Result<DynValue> {
    let n: usize = spec.shape.iter().product();
    Ok(match spec.dtype.as_str() {
        "int64" => Tensor::from_array((spec.shape.clone(), vec![0i64; n]))?.into_dyn(),
        _ => Tensor::from_array((spec.shape.clone(), vec![0f32; n]))?.into_dyn(),
    })
}

impl Listener {
    /// `threads` bounds the CPU threads the model may use (1-2 is plenty: the
    /// model runs many times faster than real time).
    pub fn open(model: &Path, manifest: &Path, threads: usize) -> Result<Self> {
        Self::from_memory(&std::fs::read(model)?, &std::fs::read(manifest)?, threads)
    }

    /// The same, from files already read (and checked) by the caller.
    pub fn from_memory(model: &[u8], manifest: &[u8], threads: usize) -> Result<Self> {
        let manifest: Manifest = serde_json::from_slice(manifest)?;
        // The decoder relies on these; a different model must not get further.
        if manifest.tokens.chars().count() + 1 != VOCAB
            || manifest.sample_rate != 16_000
            || manifest.frame_ms != 40
            || manifest.shift == 0
            || manifest.window < manifest.shift
            || manifest.window > 1024
            || manifest.states.len() > 256
            || manifest.states.iter().any(|state| {
                state
                    .shape
                    .iter()
                    .try_fold(1usize, |n, &d| n.checked_mul(d))
                    .is_none_or(|n| n > 4_000_000)
            })
        {
            return Err("The recitation model is not one this version can use".into());
        }
        let environment = ort::init().with_name("recite").build()?;
        let session = Session::builder(&environment)?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .with_intra_threads(threads.max(1))
            .map_err(|e| e.to_string())?
            .commit_from_memory(model)?;
        let states = manifest
            .states
            .iter()
            .map(zero_state)
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            session,
            manifest,
            fbank: Fbank::new(),
            states,
            feats: Vec::new(),
            consumed: 0,
            fbank_frames: 0,
            out_frames: 0,
            prev: 0,
            open: None,
            carried: false,
            speech: Vec::new(),
            voiced: Vec::new(),
            doubts: Vec::new(),
            rows: Vec::new(),
            floor: f32::INFINITY,
        })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Model output frames decoded so far; audio time is `frames * frame_ms`.
    pub fn frames(&self) -> u32 {
        self.out_frames
    }

    /// Forget all audio context, ready for a new recitation.
    pub fn reset(&mut self) -> Result<()> {
        self.states = self
            .manifest
            .states
            .iter()
            .map(zero_state)
            .collect::<Result<Vec<_>>>()?;
        self.fbank = Fbank::new();
        self.feats.clear();
        self.consumed = 0;
        self.fbank_frames = 0;
        self.out_frames = 0;
        self.prev = 0;
        self.open = None;
        self.carried = false;
        self.speech.clear();
        self.voiced.clear();
        self.doubts.clear();
        self.rows.clear();
        self.floor = f32::INFINITY;
        Ok(())
    }

    /// Whether speech was present in each output frame so far. The tracker
    /// uses this to tell a skipped word (no sound where it belongs) from one
    /// that was spoken but not recognised.
    pub fn voiced(&self) -> &[Activity] {
        &self.voiced
    }

    fn note_levels(&mut self, frames: usize) {
        let from = self.feats.len() - frames * MELS;
        for frame in self.feats[from..].chunks(MELS) {
            let level = frame[8..64].iter().sum::<f32>() / 56.0;
            // The floor follows quiet moments at once and creeps up slowly,
            // so it settles on the background rather than on speech.
            self.floor = if level < self.floor {
                level
            } else {
                self.floor + 0.0005
            };
            // A low bar on purpose: in a noisy room speech rises little above
            // the background, and missing it would turn unrecognised words
            // into false "skipped" flags.
            self.speech.push(level > self.floor + 0.6);
        }
    }

    fn note_voiced(&mut self, from: u32) {
        for t in from..self.out_frames {
            let a = (t as usize * 4).min(self.speech.len());
            let b = (a + 4).min(self.speech.len());
            let doubt = self.doubts.get((t - from) as usize).copied().unwrap_or(0.0);
            let logp = self
                .rows
                .get((t - from) as usize)
                .copied()
                .unwrap_or([0.0; VOCAB]);
            self.voiced.push(Activity {
                voiced: self.speech[a..b].iter().filter(|&&v| v).count() >= 2,
                doubt,
                logp,
            });
        }
        self.doubts.clear();
        self.rows.clear();
    }

    fn step(&mut self, keep: usize, done: &mut Vec<Phoneme>) -> Result<()> {
        let window = self.manifest.window;
        let x = self.feats[self.consumed * MELS..(self.consumed + window) * MELS].to_vec();
        let mut inputs: Vec<(String, DynValue)> = Vec::with_capacity(self.states.len() + 1);
        inputs.push((
            "x".into(),
            Tensor::from_array(([1usize, window, MELS], x))?.into_dyn(),
        ));
        for (spec, value) in self.manifest.states.iter().zip(self.states.drain(..)) {
            inputs.push((spec.name.clone(), value));
        }
        let mut outputs = self.session.run(inputs)?;
        let mut next = Vec::with_capacity(self.manifest.states.len());
        for spec in &self.manifest.states {
            next.push(
                outputs
                    .remove(format!("new_{}", spec.name))
                    .ok_or("The listener model did not return a streaming state")?,
            );
        }
        let vocab = self.manifest.tokens.chars().count() + 1;
        let log_probs = outputs
            .remove("log_probs")
            .ok_or("The listener model did not return log_probs")?;
        let (_, lp) = log_probs.try_extract_tensor::<f32>()?;
        let n = keep.min(lp.len() / vocab);
        for t in 0..n {
            let row = &lp[t * vocab..(t + 1) * vocab];
            let (mut id, mut best) = (0usize, f32::NEG_INFINITY);
            for (i, &v) in row.iter().enumerate() {
                if v > best {
                    best = v;
                    id = i;
                }
            }
            let p = best.exp();
            self.doubts
                .push(if id == 0 { 1.0 - row[0].exp() } else { 0.0 });
            let mut logp = [f32::NEG_INFINITY; VOCAB];
            for (slot, &v) in logp.iter_mut().zip(row) {
                *slot = v;
            }
            self.rows.push(logp);
            let frame = self.out_frames + t as u32;
            let same = id != 0 && id == self.prev;
            if same && let Some(open) = self.open.as_mut() {
                open.end = frame;
                open.conf = open.conf.max(p);
            } else if !(same && self.carried) {
                if let Some(open) = self.open.take() {
                    done.push(open);
                }
                self.open = (id != 0).then_some(Phoneme {
                    id: id as u8,
                    start: frame,
                    end: frame,
                    conf: p,
                });
                self.carried = false;
            }
            if id != self.prev {
                self.carried = false;
            }
            self.prev = id;
        }
        let before = self.out_frames;
        self.out_frames += n as u32;
        // A run still open at the window's end goes out with it: continuing it
        // in the next window cannot change the token.
        if let Some(open) = self.open.take() {
            done.push(open);
            self.carried = true;
        }
        self.states = next;
        drop(outputs);
        self.note_voiced(before);
        Ok(())
    }

    /// Feed 16 kHz mono samples in [-1, 1]; returns phonemes that became final.
    pub fn push(&mut self, samples: &[f32]) -> Result<Vec<Phoneme>> {
        let added = self.fbank.push(samples, &mut self.feats);
        self.fbank_frames += added;
        self.note_levels(added);
        let mut done = Vec::new();
        while self.feats.len() / MELS - self.consumed >= self.manifest.window {
            self.step(usize::MAX, &mut done)?;
            self.consumed += self.manifest.shift;
        }
        if self.consumed > 4 * self.manifest.window {
            self.feats.drain(..self.consumed * MELS);
            self.consumed = 0;
        }
        Ok(done)
    }

    /// Pad and drain the stream, returning the remaining phonemes.
    pub fn finish(&mut self) -> Result<Vec<Phoneme>> {
        let frames = self.fbank_frames as i64;
        let total = (((frames - 7).div_euclid(2) + 1).div_euclid(2)).max(0) as u32;
        let mut done = Vec::new();
        while self.out_frames < total {
            while self.feats.len() / MELS - self.consumed < self.manifest.window {
                self.feats.extend(std::iter::repeat_n(-23.0259f32, MELS));
            }
            let before = self.out_frames;
            self.step((total - self.out_frames) as usize, &mut done)?;
            self.consumed += self.manifest.shift;
            if self.out_frames == before {
                break;
            }
        }
        Ok(done)
    }
}
