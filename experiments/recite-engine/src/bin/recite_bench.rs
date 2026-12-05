//! Benchmark: builds correct and deliberately altered recitations out of real
//! per-ayah recordings and reports what the tracker flags.
//!   recite-bench <model-dir> <ref-v2.json> <clips-dir> <reciter> <surah> <first> <last> [stride]
use recite_engine::{
    audio_file::load,
    listener::{Listener, Phoneme, Result},
    reference::Reference,
    tracker::{Event, Status, Tracker},
};
use std::path::{Path, PathBuf};

const FRAME: usize = 640;

#[derive(Clone)]
struct Segment {
    word: usize,
    audio: Vec<f32>,
}

struct Outcome {
    flags: Vec<(usize, Status)>,
    lost: usize,
    position: usize,
}

struct Bench<'a> {
    listener: Listener,
    reference: &'a Reference,
    start: usize,
    end: usize,
}

impl Bench<'_> {
    fn decode(&mut self, audio: &[f32]) -> Result<Vec<Phoneme>> {
        self.listener.reset()?;
        let mut heard = Vec::new();
        for chunk in audio.chunks(1600) {
            heard.extend(self.listener.push(chunk)?);
        }
        heard.extend(self.listener.finish()?);
        Ok(heard)
    }

    fn run(&mut self, audio: &[f32]) -> Result<Outcome> {
        self.listener.reset()?;
        let mut tracker = Tracker::new(self.reference, self.start, self.end);
        let mut statuses: Vec<Option<Status>> = vec![None; self.end - self.start];
        let mut lost = 0;
        let verbose = std::env::var_os("RECITE_VERBOSE").is_some();
        let reference = self.reference;
        let mut take = |events: Vec<Event>, start: usize| {
            for event in events {
                if verbose && !matches!(event, Event::Heard { .. }) {
                    println!("      {}", event.describe(reference));
                }
                match event {
                    Event::Word { word, status, .. } => statuses[word - start] = Some(status),
                    Event::Withdrawn { word } => statuses[word - start] = Some(Status::Unclear),
                    Event::Lost { .. } => lost += 1,
                    _ => {}
                }
            }
        };
        for chunk in audio.chunks(1600) {
            let heard = self.listener.push(chunk)?;
            if verbose && !heard.is_empty() {
                let ids: Vec<u8> = heard.iter().map(|p| p.id).collect();
                println!("    + {}", reference.decode(&ids));
            }
            take(
                tracker.push(&heard, self.listener.voiced(), self.listener.frames()),
                self.start,
            );
        }
        let heard = self.listener.finish()?;
        take(
            tracker.push(&heard, self.listener.voiced(), self.listener.frames() + 60),
            self.start,
        );
        Ok(Outcome {
            flags: statuses
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.filter(|s| s.is_mistake()).map(|s| (self.start + i, s)))
                .collect(),
            lost,
            position: tracker.position(),
        })
    }
}

fn join(parts: &[&[f32]]) -> Vec<f32> {
    let mut out = Vec::new();
    for part in parts {
        let n = part.len();
        let fade = 80.min(n / 2);
        for (i, &x) in part.iter().enumerate() {
            let gain = if i < fade {
                i as f32 / fade as f32
            } else if i >= n - fade {
                (n - i) as f32 / fade as f32
            } else {
                1.0
            };
            out.push(x * gain);
        }
    }
    out
}

fn noisy(audio: &[f32], snr_db: f32) -> Vec<f32> {
    let rms = (audio.iter().map(|x| x * x).sum::<f32>() / audio.len().max(1) as f32).sqrt();
    let level = rms / 10f32.powf(snr_db / 20.0) * 3f32.sqrt();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    audio
        .iter()
        .map(|&x| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            x + ((seed >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0) * level
        })
        .collect()
}

/// Play faster or slower by resampling, which also shifts the pitch: a rough
/// stand-in for a different voice and pace.
fn warp(audio: &[f32], speed: f32) -> Vec<f32> {
    let n = (audio.len() as f32 / speed) as usize;
    (0..n)
        .map(|i| {
            let x = i as f32 * speed;
            let (a, f) = (x as usize, x.fract());
            let next = audio.get(a + 1).copied().unwrap_or(0.0);
            audio.get(a).copied().unwrap_or(0.0) * (1.0 - f) + next * f
        })
        .collect()
}

/// A small, echoey room heard through a cheap microphone: a few decaying
/// reflections, a narrow frequency band and mild clipping.
fn room(audio: &[f32]) -> Vec<f32> {
    let taps = [
        (480usize, 0.5f32),
        (1100, 0.4),
        (1900, 0.3),
        (3100, 0.22),
        (4700, 0.15),
        (7200, 0.1),
    ];
    let mut out: Vec<f32> = audio.to_vec();
    for &(delay, gain) in &taps {
        for i in delay..audio.len() {
            out[i] += audio[i - delay] * gain;
        }
    }
    // One-pole low-pass near 3 kHz, then a one-pole high-pass near 200 Hz.
    let (mut low, mut dc, mut last) = (0.0f32, 0.0f32, 0.0f32);
    for x in &mut out {
        low += 0.7 * (*x - low);
        dc = 0.92 * (dc + low - last);
        last = low;
        *x = (dc * 1.6).clamp(-0.6, 0.6);
    }
    out
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 7 {
        return Err("usage: recite-bench <model-dir> <ref> <clips-dir> <reciter> <surah> <first> <last> [stride]".into());
    }
    let model_dir = PathBuf::from(&args[0]);
    let reference = Reference::open(Path::new(&args[1]))?;
    let (clips, reciter) = (PathBuf::from(&args[2]), &args[3]);
    let (surah, first, last): (u32, u32, u32) =
        (args[4].parse()?, args[5].parse()?, args[6].parse()?);
    let stride: usize = args.get(7).map_or(Ok(3), |s| s.parse())?;
    let start = reference
        .ayah_start(surah, first)
        .ok_or("Unknown first ayah")?;
    let end = reference
        .ayahs
        .iter()
        .find(|a| a.0 == surah && a.1 == last)
        .map(|a| a.2 + a.3)
        .ok_or("Unknown last ayah")?;
    let listener = Listener::open(
        &model_dir.join("model.onnx"),
        &model_dir.join("manifest.json"),
        2,
    )?;
    let mut bench = Bench {
        listener,
        reference: &reference,
        start,
        end,
    };

    // Cut every ayah recording into its words.
    let mut segments: Vec<Segment> = Vec::new();
    let mut ayah_ranges: Vec<(usize, usize)> = Vec::new();
    let mut unsegmented = 0;
    for ayah in first..=last {
        let audio = load(&clips.join(format!("{reciter}-{surah:03}{ayah:03}.mp3")))?;
        let from = reference.ayah_start(surah, ayah).unwrap();
        let count = reference.ayahs.iter().find(|a| a.2 == from).unwrap().3;
        let heard = bench.decode(&audio)?;
        let spans = Tracker::new(&reference, from, from + count).word_spans(&heard);
        let begin = segments.len();
        if spans.len() != count {
            unsegmented += 1;
            // Keep the ayah whole, attached to its first word; never altered.
            segments.push(Segment { word: from, audio });
            ayah_ranges.push((begin, segments.len()));
            continue;
        }
        let mut cut = 0usize;
        for (i, &(word, _, last_frame)) in spans.iter().enumerate() {
            let next = if i + 1 < count {
                let gap = (last_frame as usize + 1 + spans[i + 1].1 as usize) * FRAME / 2;
                gap.clamp(cut, audio.len())
            } else {
                audio.len()
            };
            segments.push(Segment {
                word,
                audio: audio[cut..next].to_vec(),
            });
            cut = next;
        }
        ayah_ranges.push((begin, segments.len()));
    }
    let whole_ayah = |i: usize| {
        ayah_ranges.iter().any(|&(a, b)| {
            b - a == 1 && a == i && {
                let w = segments[i].word;
                reference.ayahs.iter().any(|x| x.2 == w && x.3 > 1)
            }
        })
    };
    let name = |w: usize| {
        let word = &reference.words[w];
        format!("{}:{}.{} {}", word.surah, word.ayah, word.index, word.text)
    };
    let audio_of = |list: &[usize]| {
        join(
            &list
                .iter()
                .map(|&i| segments[i].audio.as_slice())
                .collect::<Vec<_>>(),
        )
    };
    let all: Vec<usize> = (0..segments.len()).collect();
    let n = segments.len();
    println!(
        "{reciter} {surah}:{first}-{last}: {} words, {unsegmented} ayahs could not be cut into words",
        end - start
    );

    let only = std::env::var("RECITE_ONLY").ok();
    let wanted = |label: &str| only.as_ref().is_none_or(|o| label.contains(o.as_str()));
    let report = |label: &str, outcome: &Outcome, expected: &[usize]| -> (bool, usize) {
        let hit = expected
            .iter()
            .all(|w| outcome.flags.iter().any(|f| f.0 == *w));
        let extra: Vec<_> = outcome
            .flags
            .iter()
            .filter(|f| !expected.contains(&f.0))
            .collect();
        let done = outcome.position >= end;
        if !hit || !extra.is_empty() || outcome.lost > 0 || !done {
            println!(
                "  [{label}] {}{}{}{}",
                if hit {
                    String::new()
                } else {
                    format!(
                        "MISSED {}  ",
                        expected
                            .iter()
                            .map(|&w| name(w))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                },
                if extra.is_empty() {
                    String::new()
                } else {
                    format!(
                        "EXTRA {}  ",
                        extra
                            .iter()
                            .map(|f| format!("{:?} {}", f.1, name(f.0)))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                },
                if outcome.lost > 0 {
                    format!("LOST x{}  ", outcome.lost)
                } else {
                    String::new()
                },
                if done {
                    String::new()
                } else {
                    format!("STOPPED at {}", name(outcome.position.min(end - 1)))
                },
            );
        }
        (hit, extra.len())
    };

    // 1. Correct recitation, in clean and degraded audio: nothing should be flagged.
    let clean = audio_of(&all);
    let minutes = clean.len() as f32 / 16_000.0 / 60.0;
    let mut correct_runs = 0;
    let mut correct_flags = 0;
    let quiet: Vec<f32> = clean.iter().map(|x| x * 0.08).collect();
    let mut gaps = Vec::new();
    for (i, segment) in segments.iter().enumerate() {
        gaps.extend_from_slice(&segment.audio);
        if i % 5 == 4 {
            gaps.extend(std::iter::repeat_n(0.0, 16_000 * 2));
        }
    }
    for (label, audio) in [
        ("clean", clean.clone()),
        ("noise 20 dB", noisy(&clean, 20.0)),
        ("noise 10 dB", noisy(&clean, 10.0)),
        ("quiet", quiet),
        ("faster, higher voice", warp(&clean, 1.18)),
        ("slower, deeper voice", warp(&clean, 0.87)),
        ("echoey room, cheap mic", room(&clean)),
        ("room + noise 15 dB", noisy(&room(&clean), 15.0)),
        ("2 s pauses", gaps),
    ] {
        if !wanted(label) {
            continue;
        }
        let outcome = bench.run(&audio)?;
        correct_flags += report(label, &outcome, &[]).1;
        correct_runs += 1;
    }

    // 2. Going back: repeat the last three words, or restart the ayah.
    let (mut back_runs, mut back_flags) = (0, 0);
    for k in (3..n).step_by(stride * 2) {
        if (k - 3..=k).any(&whole_ayah) {
            continue;
        }
        let mut list: Vec<usize> = (0..=k).collect();
        list.extend(k - 2..n);
        if !wanted(&format!("repeat 3 words before {}", name(segments[k].word))) {
            continue;
        }
        let outcome = bench.run(&audio_of(&list))?;
        back_flags += report(
            &format!("repeat 3 words before {}", name(segments[k].word)),
            &outcome,
            &[],
        )
        .1;
        back_runs += 1;
    }
    // Finish an ayah, then go back and recite the previous ayah again.
    for pair in ayah_ranges.windows(2) {
        let ((a, _), (_, b)) = (pair[0], pair[1]);
        let mut list: Vec<usize> = (0..b).collect();
        list.extend(a..n);
        let label = format!("repeat previous ayah from {}", name(segments[a].word));
        if !wanted(&label) {
            continue;
        }
        let outcome = bench.run(&audio_of(&list))?;
        back_flags += report(&label, &outcome, &[]).1;
        back_runs += 1;
    }
    for &(a, b) in &ayah_ranges {
        if b - a < 4 {
            continue;
        }
        let k = a + (b - a) / 2;
        let mut list: Vec<usize> = (0..=k).collect();
        list.extend(a..n);
        if !wanted(&format!("restart ayah at {}", name(segments[k].word))) {
            continue;
        }
        let outcome = bench.run(&audio_of(&list))?;
        back_flags += report(
            &format!("restart ayah at {}", name(segments[k].word)),
            &outcome,
            &[],
        )
        .1;
        back_runs += 1;
    }

    // 3. One word left out.
    let (mut skip_runs, mut skip_hits, mut skip_extra) = (0, 0, 0);
    for k in (1..n.saturating_sub(1)).step_by(stride) {
        if whole_ayah(k) {
            continue;
        }
        let list: Vec<usize> = (0..n).filter(|&i| i != k).collect();
        if !wanted(&format!("skip {}", name(segments[k].word))) {
            continue;
        }
        let outcome = bench.run(&audio_of(&list))?;
        let (hit, extra) = report(
            &format!("skip {}", name(segments[k].word)),
            &outcome,
            &[segments[k].word],
        );
        skip_runs += 1;
        skip_hits += hit as usize;
        skip_extra += extra;
    }

    // 4. One word replaced by a different word from elsewhere in the passage.
    let (mut wrong_runs, mut wrong_hits, mut wrong_extra) = (0, 0, 0);
    for k in (1..n.saturating_sub(1)).step_by(stride) {
        let donor = (k + n / 2) % n;
        if whole_ayah(k) || whole_ayah(donor) {
            continue;
        }
        let (a, b) = (
            &reference.words[segments[k].word],
            &reference.words[segments[donor].word],
        );
        // Only a genuinely different word is a fair test.
        let differ = a
            .connected
            .iter()
            .filter(|p| !b.connected.contains(p))
            .count()
            + b.connected
                .iter()
                .filter(|p| !a.connected.contains(p))
                .count();
        if differ < 4 || a.connected.len() < 4 || b.connected.len() < 4 {
            continue;
        }
        let list: Vec<usize> = (0..n).map(|i| if i == k { donor } else { i }).collect();
        if !wanted(&format!(
            "say {} instead of {}",
            b.text,
            name(segments[k].word)
        )) {
            continue;
        }
        let outcome = bench.run(&audio_of(&list))?;
        let (hit, extra) = report(
            &format!("say {} instead of {}", b.text, name(segments[k].word)),
            &outcome,
            &[segments[k].word],
        );
        wrong_runs += 1;
        wrong_hits += hit as usize;
        wrong_extra += extra;
    }

    // 5. A whole ayah left out.
    let (mut ayah_runs, mut ayah_hits, mut ayah_extra) = (0, 0, 0);
    for &(a, b) in ayah_ranges
        .iter()
        .skip(1)
        .take(ayah_ranges.len().saturating_sub(2))
    {
        if b - a < 2 {
            continue;
        }
        let list: Vec<usize> = (0..n).filter(|i| !(a..b).contains(i)).collect();
        let expected: Vec<usize> = (a..b).map(|i| segments[i].word).collect();
        if !wanted(&format!("skip ayah of {}", name(segments[a].word))) {
            continue;
        }
        let outcome = bench.run(&audio_of(&list))?;
        let (hit, extra) = report(
            &format!("skip ayah of {}", name(segments[a].word)),
            &outcome,
            &expected,
        );
        ayah_runs += 1;
        ayah_hits += hit as usize;
        ayah_extra += extra;
    }

    println!(
        "SUMMARY {reciter} {surah}:{first}-{last} ({minutes:.1} min)\n  correct recitation: {correct_flags} false flags in {correct_runs} runs\n  going back:         {back_flags} false flags in {back_runs} runs\n  skipped word:       {skip_hits}/{skip_runs} caught, {skip_extra} extra flags\n  wrong word:         {wrong_hits}/{wrong_runs} caught, {wrong_extra} extra flags\n  skipped ayah:       {ayah_hits}/{ayah_runs} caught, {ayah_extra} extra flags"
    );
    Ok(())
}
