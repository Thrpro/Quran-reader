//! Recite mode: the microphone and recognition engine run on their own thread;
//! the interface thread turns their results into the hidden/revealed mushaf
//! and the review list.
use crate::recite_view::{self, Mark, ReciteView};
use crate::{Queue, ReaderWindow, ReciteRow, ResolveKind, State, Task};
use recite_engine::{
    follow::{Followed, Follower},
    judge::{self, Kind, Slip},
    listener::Listener,
    locate::Locator,
    reference::Reference,
    resample::Resampler,
    tracker::{Event, Status},
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

enum Command {
    /// Listen, finding the place first; `near` is a word on the page shown.
    /// Ignored once a later start or a cancel has changed the wanted number.
    Start {
        near: Option<usize>,
        id: u64,
    },
    Stop,
    Hint,
    /// Write the last session's audio to this file.
    Save(PathBuf),
}

enum Update {
    Ready(Arc<Reference>),
    Started(u64),
    /// The reciter's place was found (or found again after a jump).
    Located(usize),
    Event(Event),
    Level(f32),
    Stopped,
    Saved(std::result::Result<PathBuf, String>),
    /// What went wrong, in English and in Arabic, and the system's own detail.
    Error(&'static str, &'static str, String),
    /// The model's files are not the expected ones: it needs downloading again.
    Damaged,
}

/// The one model and reference this version accepts (model r3).
const FILES: [(&str, &str); 3] = [
    (
        "model/model.onnx",
        "708e94991f40b84f8de67421c19712bd5c2b27825f5c3f574ebf673683981d28",
    ),
    (
        "model/manifest.json",
        "fa528a070f90c95d53ea20418ea50ec735fe24c188ac9ef136f3c21a0fbccbed",
    ),
    (
        "reference/ref-v2.json",
        "f236384ea91e81ad554ba2777bc4073c3ff41e34120343a8a474571c577b7727",
    ),
];

/// The SHA-256 this version accepts for one model file.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn expected_hash(path: &str) -> Option<&'static str> {
    FILES
        .iter()
        .find(|(name, _)| *name == path)
        .map(|(_, hash)| *hash)
}

/// Where the model is kept: a `Recite` folder beside the program, where an
/// installed Linux app or a macOS bundle keeps its data, or in the profile,
/// where Options downloads it.
fn model_root(profile: Option<PathBuf>) -> Option<PathBuf> {
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(i) = args.iter().position(|a| a == "--recite-model") {
        return args.get(i + 1).map(PathBuf::from);
    }
    let beside = std::env::current_exe().ok()?.parent()?.to_path_buf();
    [
        Some(beside.join("Recite")),
        Some(beside.join("../share/quran-mushaf-reader/Recite")),
        Some(beside.join("../Resources/Recite")),
        profile.map(|p| p.join("Recite")),
    ]
    .into_iter()
    .flatten()
    // A file cut short by a full disk or a failed copy does not count, so
    // Options offers the download again.
    .find(|root| crate::recite_model::installed(root))
}

/// Reads a model file and checks it is exactly the expected one. What was
/// checked is what is used: the file is not opened again.
fn verified(root: &std::path::Path, file: &str) -> Result<Vec<u8>> {
    let (_, expected) = FILES
        .iter()
        .find(|(name, _)| *name == file)
        .ok_or("Unknown recitation file")?;
    let path = root.join(file);
    if std::fs::metadata(&path)?.len() > 96 * 1024 * 1024 {
        return Err("The recitation model is larger than expected".into());
    }
    let bytes = std::fs::read(path)?;
    if crate::recitation::sha256(&bytes) != *expected {
        return Err("The recitation model is damaged or is not the expected one".into());
    }
    Ok(bytes)
}

/// What keeps the sound coming, the sound, and its sample rate.
type Source = (Box<dyn std::any::Any>, mpsc::Receiver<Vec<f32>>, u32);
type Listening = (
    Follower,
    Box<dyn std::any::Any>,
    mpsc::Receiver<Vec<f32>>,
    Resampler,
);

/// The session thread: loads the model once, then listens while started.
fn run(
    root: PathBuf,
    commands: mpsc::Receiver<Command>,
    updates: mpsc::Sender<Update>,
    wanted: &AtomicU64,
    wake: impl Fn(),
) {
    let send = |update: Update| {
        let _ = updates.send(update);
        wake();
    };
    let damaged = std::cell::Cell::new(false);
    let verified =
        |root: &Path, file: &str| verified(root, file).inspect_err(|_| damaged.set(true));
    let loaded = (|| -> Result<(Listener, Arc<Reference>)> {
        let reference = Arc::new(Reference::parse(&verified(
            &root,
            "reference/ref-v2.json",
        )?)?);
        let listener = Listener::from_memory(
            &verified(&root, "model/model.onnx")?,
            &verified(&root, "model/manifest.json")?,
            2,
        )?;
        Ok((listener, reference))
    })();
    let (mut listener, reference) = match loaded {
        Ok(value) => value,
        Err(error) => {
            if damaged.get() {
                send(Update::Damaged);
            }
            send(Update::Error(
                "The recitation model could not be loaded",
                "تعذّر تحميل نموذج التسميع",
                error.to_string(),
            ));
            return;
        }
    };
    let locator = Arc::new(Locator::new(&reference));
    send(Update::Ready(reference.clone()));
    let mut session: Option<Listening> = None;
    // The latest session's audio (16 kHz), kept until the next one starts so
    // it can be saved on request. At most 30 minutes.
    let mut recorded: Vec<i16> = Vec::new();
    let mut level_sent = Instant::now();
    let mut peak = 0f32;
    // Set by the microphone when it fails during a session.
    let broken = Arc::new(AtomicBool::new(false));
    loop {
        let command = if session.is_some() {
            match commands.try_recv() {
                Ok(command) => Some(command),
                Err(mpsc::TryRecvError::Empty) => None,
                // Nobody is left to stop the microphone.
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        } else {
            match commands.recv() {
                Ok(command) => Some(command),
                Err(_) => return,
            }
        };
        match command {
            Some(Command::Start { near, id }) => {
                session = None;
                // Closed or restarted before its turn came.
                if wanted.load(Ordering::Acquire) != id {
                    continue;
                }
                recorded.clear();
                if let Err(error) = listener.reset() {
                    send(Update::Error(
                        "Reciting stopped because of a problem",
                        "توقف التسميع بسبب مشكلة",
                        error.to_string(),
                    ));
                    continue;
                }
                broken.store(false, Ordering::Release);
                match test_files().map_or_else(|| open_microphone(&broken), play_files) {
                    Ok((stream, audio, rate)) => {
                        session = Some((
                            Follower::new(reference.clone(), locator.clone(), near),
                            stream,
                            audio,
                            Resampler::new(rate, 16_000),
                        ));
                        send(Update::Started(id));
                    }
                    Err(error) => send(Update::Error(
                        "The microphone could not be opened",
                        "تعذّر فتح الميكروفون",
                        error.to_string(),
                    )),
                }
            }
            Some(Command::Stop) => {
                if let Some((mut follower, stream, audio, mut resampler)) = session.take() {
                    drop(stream);
                    let mut samples = Vec::new();
                    while let Ok(chunk) = audio.try_recv() {
                        resampler.push(&chunk, &mut samples);
                    }
                    record(&mut recorded, &samples);
                    for item in last_words(&mut listener, &mut follower, &samples) {
                        send(Update::Event(item));
                    }
                    send(Update::Stopped);
                }
            }
            Some(Command::Save(path)) => {
                send(Update::Saved(
                    write_wav(&path, &recorded)
                        .map(|_| path)
                        .map_err(|e| e.to_string()),
                ));
            }
            Some(Command::Hint) => {
                if let Some((follower, ..)) = &mut session {
                    for item in follower.hint() {
                        if let Followed::Event(event) = item {
                            send(Update::Event(event));
                        }
                    }
                }
            }
            None => {}
        }
        let Some((follower, _, audio, resampler)) = &mut session else {
            continue;
        };
        if broken.swap(false, Ordering::AcqRel) {
            session = None;
            send(Update::Error(
                "The microphone stopped working",
                "توقف الميكروفون عن العمل",
                String::new(),
            ));
            continue;
        }
        let chunk = match audio.recv_timeout(Duration::from_millis(40)) {
            Ok(chunk) => chunk,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let ended = session.take();
                if test_files().is_some() {
                    // A test recording simply came to its end.
                    if let Some((mut follower, ..)) = ended {
                        for item in last_words(&mut listener, &mut follower, &[]) {
                            send(Update::Event(item));
                        }
                    }
                    send(Update::Stopped);
                } else {
                    send(Update::Error(
                        "The microphone stopped sending sound",
                        "توقف الميكروفون عن إرسال الصوت",
                        String::new(),
                    ));
                }
                continue;
            }
        };
        let mut samples = Vec::with_capacity(chunk.len() / 2);
        resampler.push(&chunk, &mut samples);
        record(&mut recorded, &samples);
        peak = samples.iter().fold(peak, |p, x| p.max(x.abs()));
        if level_sent.elapsed() >= Duration::from_millis(90) {
            send(Update::Level((peak * 4.).min(1.)));
            peak = 0.;
            level_sent = Instant::now();
        }
        let heard = match listener.push(&samples) {
            Ok(heard) => heard,
            Err(error) => {
                session = None;
                send(Update::Error(
                    "Reciting stopped because of a problem",
                    "توقف التسميع بسبب مشكلة",
                    error.to_string(),
                ));
                continue;
            }
        };
        for item in follower.push(&heard, listener.voiced(), listener.frames()) {
            send(match item {
                Followed::Located { word } => Update::Located(word),
                Followed::Event(event) => Update::Event(event),
            });
        }
    }
}

/// Keeps the session's sound so it can be saved, up to 30 minutes of it.
fn record(recorded: &mut Vec<i16>, samples: &[f32]) {
    let room = (16_000 * 60 * 30usize).saturating_sub(recorded.len());
    recorded.extend(
        samples
            .iter()
            .take(room)
            .map(|&x| (x.clamp(-1.0, 1.0) * 32767.0) as i16),
    );
}

/// What the recognizer still had in hand when the reciter stopped: usually the
/// last word, which it only settles once more sound follows. Stopping in the
/// middle of a word sounds just like a wrong one, so nothing is flagged here.
fn last_words(listener: &mut Listener, follower: &mut Follower, samples: &[f32]) -> Vec<Event> {
    let heard = listener.push(samples).and_then(|mut heard| {
        heard.extend(listener.finish()?);
        Ok(heard)
    });
    let Ok(heard) = heard else {
        return Vec::new();
    };
    // As after a pause, so the follower decides now.
    const PAUSE_FRAMES: u32 = 60;
    follower
        .push(&heard, listener.voiced(), listener.frames() + PAUSE_FRAMES)
        .into_iter()
        .filter_map(|item| match item {
            Followed::Event(event) => Some(event),
            Followed::Located { .. } => None,
        })
        .filter(|event| match event {
            Event::Word { status, .. } => !status.is_mistake(),
            Event::Heard { .. } | Event::Finished => true,
            _ => false,
        })
        .collect()
}

fn write_wav(path: &std::path::Path, samples: &[i16]) -> Result<()> {
    if samples.is_empty() {
        return Err("There is no recording to save yet.".into());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&32_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, out)?;
    Ok(())
}

/// For testing without speaking: `--recite-file a.mp3,b.mp3` plays recordings
/// into the session in real time instead of the microphone.
fn test_files() -> Option<Vec<PathBuf>> {
    let args: Vec<_> = std::env::args().collect();
    let i = args.iter().position(|a| a == "--recite-file")?;
    Some(args.get(i + 1)?.split(',').map(PathBuf::from).collect())
}

fn play_files(files: Vec<PathBuf>) -> Result<Source> {
    const RATE: u32 = 48_000;
    let mut audio = Vec::new();
    for file in &files {
        let mut decoder =
            crate::recitation::Decoder::open(Box::new(std::fs::File::open(file)?), RATE)
                .map_err(|e| e.to_string())?;
        let mut block = Vec::new();
        while decoder.next(&mut block).map_err(|e| e.to_string())? {
            audio.extend(block.as_chunks::<2>().0.iter().map(|[l, r]| (l + r) / 2.));
            block.clear();
        }
    }
    let (send, receive) = mpsc::channel();
    let handle = thread::spawn(move || {
        let began = Instant::now();
        for (i, chunk) in audio.chunks(RATE as usize / 10).enumerate() {
            let due = Duration::from_millis(100 * i as u64);
            if let Some(wait) = due.checked_sub(began.elapsed()) {
                thread::sleep(wait);
            }
            if send.send(chunk.to_vec()).is_err() {
                return;
            }
        }
        // Then a few seconds of silence, as after a real recitation.
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(100));
            if send.send(vec![0.0; RATE as usize / 10]).is_err() {
                return;
            }
        }
    });
    Ok((Box::new(handle), receive, RATE))
}

fn open_microphone(broken: &Arc<AtomicBool>) -> Result<Source> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let device = cpal::default_host()
        .default_input_device()
        .ok_or("no microphone is connected")?;
    let config = device.default_input_config()?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    let (send, receive) = mpsc::channel::<Vec<f32>>();
    let broken = broken.clone();
    let failed = move |error: cpal::Error| {
        // A dropped buffer or a changed route is not the end of the session.
        if matches!(
            error.kind(),
            cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated
        ) {
            broken.store(true, Ordering::Release);
        }
    };
    macro_rules! stream {
        ($t:ty, $scale:expr) => {{
            device.build_input_stream(
                config.clone().into(),
                move |data: &[$t], _: &_| {
                    let mono: Vec<f32> = data
                        .chunks(channels)
                        .map(|f| {
                            f.iter().map(|&x| x as f32 * $scale).sum::<f32>() / channels as f32
                        })
                        .collect();
                    let _ = send.send(mono);
                },
                failed,
                None,
            )?
        }};
    }
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => stream!(f32, 1.0),
        cpal::SampleFormat::I16 => stream!(i16, 1.0 / 32768.0),
        cpal::SampleFormat::I32 => stream!(i32, 1.0 / 2147483648.0),
        other => return Err(format!("unsupported microphone format {other:?}").into()),
    };
    stream.play()?;
    Ok((Box::new(stream), receive, rate))
}

/// A soft two-note chime: rising when listening starts, falling when it stops.
fn chime(rising: bool) {
    thread::spawn(move || {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let Some(device) = cpal::default_host().default_output_device() else {
            return;
        };
        let Ok(config) = device.default_output_config() else {
            return;
        };
        if config.sample_format() != cpal::SampleFormat::F32 {
            return;
        }
        let rate = config.sample_rate() as f32;
        let channels = config.channels() as usize;
        let notes = if rising {
            [659.25, 987.77]
        } else {
            [987.77, 659.25]
        };
        let note = (0.11 * rate) as usize;
        let total = note * 2 + (0.12 * rate) as usize;
        let mut t = 0usize;
        let stream = device.build_output_stream(
            config.into(),
            move |data: &mut [f32], _: &_| {
                for frame in data.chunks_mut(channels) {
                    let value = if t < total {
                        let which = (t / note).min(1);
                        let local = (t - which * note) as f32 / rate;
                        let length = if which == 1 {
                            (total - note) as f32 / rate
                        } else {
                            note as f32 / rate
                        };
                        // Quick attack, gentle decay.
                        let envelope =
                            (local / 0.008).min(1.) * (1. - local / length).max(0.).powf(2.);
                        (2. * std::f32::consts::PI * notes[which] * local).sin() * envelope * 0.16
                    } else {
                        0.
                    };
                    t += 1;
                    for sample in frame {
                        *sample = value;
                    }
                }
            },
            |_| {},
            None,
        );
        if let Ok(stream) = stream
            && stream.play().is_ok()
        {
            thread::sleep(Duration::from_millis(420));
        }
    });
}

/// One entry of the review list.
struct Row {
    word: usize,
    mark: Mark,
    detail: String,
}

/// What was heard the last time a word was recited.
#[derive(Clone)]
struct Detail {
    status: Status,
    heard: Vec<u8>,
    slips: Vec<Slip>,
    said: Option<usize>,
}

/// One changed sound, in words.
fn explain(reference: &Reference, slip: &Slip, arabic: bool) -> String {
    let vowel = |id: u8| match reference.decode(&[id]).as_str() {
        "َ" => if arabic { "فتحة" } else { "fatha (a)" }.to_string(),
        "ُ" => if arabic { "ضمة" } else { "damma (u)" }.to_string(),
        "ِ" => if arabic { "كسرة" } else { "kasra (i)" }.to_string(),
        other => other.to_string(),
    };
    let letter = |id: u8| reference.spell(&[id]);
    match (slip.kind, arabic) {
        (Kind::Letter, true) => {
            format!("«{}» قُرئت «{}»", letter(slip.expected), letter(slip.heard))
        }
        (Kind::Letter, false) => format!(
            "{} was recited as {}",
            letter(slip.expected),
            letter(slip.heard)
        ),
        (Kind::Vowel, true) => format!("{} قُرئت {}", vowel(slip.expected), vowel(slip.heard)),
        (Kind::Vowel, false) => format!(
            "{} was recited as {}",
            vowel(slip.expected),
            vowel(slip.heard)
        ),
        (Kind::FinalVowel, true) => format!(
            "حركة آخر الكلمة: {} قُرئت {}",
            vowel(slip.expected),
            vowel(slip.heard)
        ),
        (Kind::FinalVowel, false) => format!(
            "Word ending: {} was recited as {}",
            vowel(slip.expected),
            vowel(slip.heard)
        ),
        (Kind::Missing, true) => format!("لم يُسمع حرف «{}»", letter(slip.expected)),
        (Kind::Missing, false) => format!("{} was not heard", letter(slip.expected)),
        (Kind::Extra, true) => format!("حرف زائد «{}»", letter(slip.heard)),
        (Kind::Extra, false) => format!("{} was added", letter(slip.heard)),
    }
}

/// A short account of a wrong word, for the review list.
fn summary(reference: &Reference, detail: &Detail, arabic: bool) -> String {
    if !detail.slips.is_empty() {
        let joint = if arabic { "، " } else { ", " };
        return detail
            .slips
            .iter()
            .map(|s| explain(reference, s, arabic))
            .collect::<Vec<_>>()
            .join(joint);
    }
    if let Some(said) = detail.said {
        let w = &reference.words[said];
        return if arabic {
            format!("سُمع ما يشبه {} ({}:{})", w.text, w.surah, w.ayah)
        } else {
            format!("sounded like {} ({}:{})", w.text, w.surah, w.ayah)
        };
    }
    let heard = reference.spell(&detail.heard);
    if arabic {
        format!("سُمع «{heard}»")
    } else {
        format!("heard “{heard}”")
    }
}

/// Saved sessions are the user's own recordings: kept in Documents, never in
/// the program's folder, which an update or clean-up may replace.
fn sessions_folder() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let home = PathBuf::from(home);
    home.is_absolute()
        .then(|| home.join("Documents").join("Quran Recite").join("Sessions"))
}

struct Worker {
    commands: mpsc::Sender<Command>,
    updates: mpsc::Receiver<Update>,
    thread: thread::JoinHandle<()>,
    /// The start the reader last asked for, if not cancelled since.
    wanted: Arc<AtomicU64>,
}

impl Worker {
    fn start(ui: &ReaderWindow, profile: &Path) -> std::result::Result<Self, String> {
        let root = model_root(Some(profile.to_path_buf())).ok_or(if ui.get_arabic() {
            "نموذج التسميع ليس على هذا الجهاز. نزّله من الخيارات، قسم التسميع."
        } else {
            "The Recite model is not on this device. Download it in Options, under Recite."
        })?;
        let (commands, command_rx) = mpsc::channel();
        let (update_tx, updates) = mpsc::channel();
        let weak = ui.as_weak();
        let wanted = Arc::new(AtomicU64::new(0));
        let asked = wanted.clone();
        let thread = thread::Builder::new()
            .name("recite".into())
            .spawn(move || {
                run(root, command_rx, update_tx, &asked, move || {
                    let _ = weak.upgrade_in_event_loop(|ui| ui.invoke_recite_poll());
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            commands,
            updates,
            thread,
            wanted,
        })
    }
}

struct Ui {
    /// The session thread, once it is needed: loading the model takes about
    /// 100 MB, so a reader who never recites never pays for it.
    worker: Option<Worker>,
    reference: Option<Arc<Reference>>,
    view: ReciteView,
    rows: Vec<Row>,
    details: HashMap<usize, Detail>,
    correct: usize,
    active: bool,
    finished: bool,
    lost: bool,
    /// A start asked for before the model finished loading: the page's first ayah.
    waiting: Option<(u32, u32)>,
    /// Counts starts and cancels; a session from an earlier one is ignored.
    session: u64,
    /// The downloaded model turned out not to be the expected one.
    damaged: bool,
    /// The ayah last brought into view.
    shown_ayah: Option<(u32, u32)>,
    /// Listening for where the reciter is, before following.
    locating: bool,
    /// The last progress message, to return to after a passing note.
    last_status: String,
    /// The settings folder; a downloaded model is kept in its Recite folder.
    profile: PathBuf,
    /// The model download from Options, while it runs, and what watches it.
    download: Option<crate::recite_model::Download>,
    download_timer: Rc<slint::Timer>,
}

pub struct Recite {
    inner: Rc<RefCell<Ui>>,
}

impl Ui {
    fn send(&self, command: Command) {
        if let Some(worker) = &self.worker {
            let _ = worker.commands.send(command);
        }
    }

    fn begin(&self, near: Option<usize>) {
        if let Some(worker) = &self.worker {
            worker.wanted.store(self.session, Ordering::Release);
        }
        self.send(Command::Start {
            near,
            id: self.session,
        });
    }

    /// Forgets a start still being prepared, so the microphone does not open
    /// after Recite was closed, turned off or its model removed.
    fn cancel_start(&mut self, ui: &ReaderWindow) {
        self.waiting = None;
        self.session += 1;
        if let Some(worker) = &self.worker {
            worker.wanted.store(self.session, Ordering::Release);
        }
        self.send(Command::Stop);
        ui.set_recite_loading(false);
    }
}

impl Drop for Recite {
    fn drop(&mut self) {
        // The session thread ends when its command channel closes.
        self.inner.borrow().send(Command::Stop);
    }
}

fn surah_name(state: &State, surah: u32, arabic: bool) -> String {
    state
        .surahs
        .iter()
        .find(|s| s.id == surah)
        .map(|s| {
            if arabic {
                s.name_arabic.clone()
            } else {
                s.name_simple.clone()
            }
        })
        .unwrap_or_else(|| surah.to_string())
}

/// The first ayah on the page being read.
fn first_ayah_of_page(state: &State) -> (u32, u32) {
    let page = state.page.max(1);
    // In a spread the right-hand (odd) page is read first.
    let page = if page.is_multiple_of(2) && page > 1 {
        page - 1
    } else {
        page
    };
    if page <= 1 || state.page_last.len() < (page - 1) as usize {
        return (1, 1);
    }
    let (surah, ayah) = state.page_last[(page - 2) as usize];
    let count = state
        .surahs
        .iter()
        .find(|s| s.id == surah)
        .map_or(ayah, |s| s.verses_count);
    if ayah < count {
        (surah, ayah + 1)
    } else {
        (surah + 1, 1)
    }
}

impl Recite {
    pub fn open(
        ui: &ReaderWindow,
        state: &Rc<RefCell<State>>,
        queue: &Arc<Queue>,
        profile: &Path,
    ) -> Self {
        let ayah_base = ReciteView::ayah_base(state.borrow().surahs.iter().map(|s| s.verses_count));
        let inner = Rc::new(RefCell::new(Ui {
            worker: None,
            reference: None,
            view: ReciteView {
                hide: true,
                ayah_base,
                ..Default::default()
            },
            rows: Vec::new(),
            details: HashMap::new(),
            correct: 0,
            active: false,
            finished: false,
            lost: false,
            waiting: None,
            session: 0,
            damaged: false,
            shown_ayah: None,
            locating: false,
            last_status: String::new(),
            profile: profile.to_path_buf(),
            download: None,
            download_timer: Rc::default(),
        }));
        Self::wire(ui, state, queue, &inner);
        Self::wire_model(ui, &inner);
        // Kept as its own small file: an earlier version of the app can still
        // read the settings.
        let seen = profile.join("recite-introduced");
        ui.set_recite_introduced(seen.is_file());
        ui.on_recite_introduced_changed(move || {
            let _ = std::fs::write(&seen, b"1");
        });
        if test_files().is_some() {
            // Testing: start on the page shown, as if the microphone were pressed.
            ui.set_recite_enabled(true);
            ui.set_recite_introduced(true);
            let weak = ui.as_weak();
            slint::Timer::single_shot(Duration::from_secs(2), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_recite_start();
                }
            });
        }
        Self { inner }
    }

    fn wire(
        ui: &ReaderWindow,
        state: &Rc<RefCell<State>>,
        queue: &Arc<Queue>,
        inner: &Rc<RefCell<Ui>>,
    ) {
        Self::show_idle(ui);
        {
            // Opening the bar or changing the language: the waiting text in
            // the language shown, unless a session or its results are there.
            let (weak, inner) = (ui.as_weak(), inner.clone());
            ui.on_recite_refresh_idle(move || {
                let Some(ui) = weak.upgrade() else { return };
                let Ok(me) = inner.try_borrow() else { return };
                if !me.active && !me.finished && me.rows.is_empty() && !ui.get_recite_loading() {
                    Self::show_idle(&ui);
                }
            });
        }
        {
            let (weak, state, queue, inner) =
                (ui.as_weak(), state.clone(), queue.clone(), inner.clone());
            ui.on_recite_open_changed(move || {
                let Some(ui) = weak.upgrade() else { return };
                let Ok(me) = inner.try_borrow() else { return };
                let shown = Self::marks_shown(&ui, &me);
                ui.set_recite_details(shown && !me.details.is_empty());
                drop(me);
                if !shown {
                    ui.set_recite_word_open(false);
                }
                // Drawn again only if that changes the page.
                let drawn = state.borrow().recite_generation != 0;
                if shown != drawn {
                    Self::publish(&ui, &state, &queue, &inner);
                }
            });
        }
        {
            let (weak, state, queue, inner) =
                (ui.as_weak(), state.clone(), queue.clone(), inner.clone());
            ui.on_recite_start(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_recite_open(true);
                let key = first_ayah_of_page(&state.borrow());
                // The microphone would hear a playing reciter.
                if ui.get_audio_active() {
                    ui.invoke_audio_end();
                }
                let mut me = inner.borrow_mut();
                if me.worker.as_ref().is_none_or(|w| w.thread.is_finished()) {
                    me.worker = None;
                    me.reference = None;
                    match Worker::start(&ui, &me.profile) {
                        Ok(worker) => me.worker = Some(worker),
                        Err(error) => {
                            ui.set_recite_status(error.into());
                            return;
                        }
                    }
                }
                me.rows.clear();
                me.details.clear();
                ui.set_recite_details(false);
                ui.set_recite_word_open(false);
                ui.set_recite_rows(ModelRc::default());
                ui.set_recite_mistakes(0);
                me.correct = 0;
                me.finished = false;
                me.lost = false;
                me.locating = true;
                me.view.marks.clear();
                // Nothing is hidden until the place is found.
                me.view.start = 0;
                me.view.end = 0;
                me.view.current = None;
                me.shown_ayah = None;
                ui.set_recite_place("".into());
                ui.set_recite_progress(0.);
                let near = me.reference.as_ref().map(|r| r.ayah_start(key.0, key.1));
                me.session += 1;
                me.active = false;
                match near {
                    Some(near) => me.begin(near),
                    None => me.waiting = Some(key),
                }
                ui.set_recite_loading(true);
                ui.set_recite_title(
                    if ui.get_arabic() {
                        "التسميع"
                    } else {
                        "Recite"
                    }
                    .into(),
                );
                ui.set_recite_status(
                    if ui.get_arabic() {
                        "جارٍ التحضير…"
                    } else {
                        "Getting ready…"
                    }
                    .into(),
                );
                drop(me);
                Self::publish(&ui, &state, &queue, &inner);
            });
        }
        {
            let (weak, inner) = (ui.as_weak(), inner.clone());
            ui.on_recite_stop(move || {
                let Some(ui) = weak.upgrade() else { return };
                let mut me = inner.borrow_mut();
                if me.active {
                    me.send(Command::Stop);
                } else {
                    me.cancel_start(&ui);
                    Self::show_idle(&ui);
                }
            });
        }
        {
            let (weak, inner) = (ui.as_weak(), inner.clone());
            ui.on_recite_save(move || {
                let Some(ui) = weak.upgrade() else { return };
                let me = inner.borrow();
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let Some(dir) = sessions_folder() else {
                    return;
                };
                let base = dir.join(format!("session-{stamp}"));
                // What the app judged, beside the audio, so the two can be
                // compared with what was actually recited.
                let mut log = String::new();
                if let Some(reference) = &me.reference {
                    let w = &reference.words[me.view.start.min(reference.words.len() - 1)];
                    log += &format!("start {}:{} word {}\n", w.surah, w.ayah, w.index);
                    for row in &me.rows {
                        let w = &reference.words[row.word];
                        log += &format!(
                            "{:?}\t{}:{} word {}\t{}\t{}\n",
                            row.mark, w.surah, w.ayah, w.index, w.text, row.detail
                        );
                    }
                }
                log += "\nYour notes (what you actually recited, any mistakes made on purpose):\n";
                if let Err(error) = std::fs::create_dir_all(&dir)
                    .and_then(|()| std::fs::write(base.with_extension("txt"), log))
                {
                    ui.set_recite_status(error.to_string().into());
                    return;
                }
                me.send(Command::Save(base.with_extension("wav")));
                ui.set_recite_status(
                    if ui.get_arabic() {
                        "جارٍ الحفظ…"
                    } else {
                        "Saving…"
                    }
                    .into(),
                );
            });
        }
        ui.on_recite_strict_changed(|strict| {
            judge::set_limits(if strict { judge::STRICT } else { judge::NORMAL });
        });
        {
            let (weak, inner) = (ui.as_weak(), inner.clone());
            ui.on_recite_word(move |first, last, x, y| {
                let Some(ui) = weak.upgrade() else {
                    return false;
                };
                let me = inner.borrow();
                let Some(reference) = &me.reference else {
                    return false;
                };
                let arabic = ui.get_arabic();
                let Some((word, detail)) = (first as usize..=last as usize)
                    .find_map(|w| me.details.get(&w).map(|d| (w, d)))
                else {
                    return false;
                };
                // Never give away a word that is hidden again for another try.
                let page_word = recite_view::PageWord::Word {
                    first: word,
                    last: word,
                };
                if me.active && me.view.is_hidden(page_word) {
                    return true;
                }
                let w = &reference.words[word];
                let marked = me.view.marks.get(&word).copied();
                let (kind, verdict) = match (marked, detail.status) {
                    (Some(Mark::Wrong), _) => (0, if arabic { "مختلفة" } else { "Different" }),
                    (Some(Mark::Skipped), _) => (1, if arabic { "سقط" } else { "Skipped" }),
                    (Some(Mark::Hinted), _) => (2, if arabic { "تلقين" } else { "Hint" }),
                    (Some(Mark::Corrected), _) => (3, if arabic { "صُحّح" } else { "Fixed" }),
                    (None, Status::Unclear) => (4, if arabic { "غير واضح" } else { "Unclear" }),
                    (None, _) => (
                        3,
                        if arabic {
                            "كالمتوقع"
                        } else {
                            "As expected"
                        },
                    ),
                };
                let mut notes: Vec<slint::SharedString> = Vec::new();
                for slip in &detail.slips {
                    notes.push(explain(reference, slip, arabic).into());
                }
                if let Some(said) = detail.said {
                    let w = &reference.words[said];
                    notes.push(
                        if arabic {
                            format!("يشبه {} من الآية {}:{}", w.text, w.surah, w.ayah)
                        } else {
                            format!("Sounds like {} from {}:{}", w.text, w.surah, w.ayah)
                        }
                        .into(),
                    );
                }
                match marked {
                    Some(Mark::Skipped) => notes.push(
                        if arabic {
                            "لم تُسمع هذه الكلمة"
                        } else {
                            "This word was not heard"
                        }
                        .into(),
                    ),
                    Some(Mark::Hinted) => notes.push(
                        if arabic {
                            "ظهرت بالتلقين"
                        } else {
                            "Shown as a hint"
                        }
                        .into(),
                    ),
                    Some(Mark::Corrected) => notes.push(
                        if arabic {
                            "أخطأت ثم قرأتها صحيحة. هذا ما سُمع أول مرة"
                        } else {
                            "Recited correctly afterwards. This is what was heard first"
                        }
                        .into(),
                    ),
                    None if detail.status == Status::Unclear => notes.push(
                        if arabic {
                            "لم تُسمع بوضوح يكفي للحكم، فقُبلت"
                        } else {
                            "Not heard clearly enough to judge, so it was accepted"
                        }
                        .into(),
                    ),
                    _ => {}
                }
                ui.set_recite_word_kind(kind);
                ui.set_recite_word_verdict(verdict.into());
                ui.set_recite_word_place(format!("{}:{}", w.surah, w.ayah).into());
                ui.set_recite_word_expected(w.text.clone().into());
                ui.set_recite_word_heard(reference.spell(&detail.heard).into());
                ui.set_recite_word_notes(ModelRc::new(VecModel::from(notes)));
                ui.set_recite_word_x(x);
                ui.set_recite_word_y(y);
                ui.set_recite_word_open(true);
                true
            });
        }
        {
            let inner = inner.clone();
            ui.on_recite_hint(move || {
                inner.borrow().send(Command::Hint);
            });
        }
        {
            let (weak, state, queue, inner) =
                (ui.as_weak(), state.clone(), queue.clone(), inner.clone());
            ui.on_recite_hide_changed(move |hide| {
                let Some(ui) = weak.upgrade() else { return };
                inner.borrow_mut().view.hide = hide;
                Self::publish(&ui, &state, &queue, &inner);
            });
        }
        {
            let (weak, state, queue, inner) =
                (ui.as_weak(), state.clone(), queue.clone(), inner.clone());
            ui.on_recite_show(move |index| {
                let Some(ui) = weak.upgrade() else { return };
                let me = inner.borrow();
                let (Some(row), Some(reference)) = (me.rows.get(index as usize), &me.reference)
                else {
                    return;
                };
                let word = &reference.words[row.word];
                Self::bring_into_view(&ui, &state, &queue, (word.surah, word.ayah));
            });
        }
        {
            let (weak, state, queue, inner) =
                (ui.as_weak(), state.clone(), queue.clone(), inner.clone());
            ui.on_recite_poll(move || {
                if let Some(ui) = weak.upgrade() {
                    Self::poll(&ui, &state, &queue, &inner);
                }
            });
        }
    }

    fn show_idle(ui: &ReaderWindow) {
        let arabic = ui.get_arabic();
        ui.set_recite_title(if arabic { "التسميع" } else { "Recite" }.into());
        ui.set_recite_status(
            if arabic {
                "اضغط الميكروفون وابدأ التلاوة من أي موضع"
            } else {
                "Press the microphone and recite from anywhere"
            }
            .into(),
        );
    }

    /// Whether the model is here, and whether it is the downloaded copy that
    /// Options may remove (not one shipped beside the app).
    fn show_model(ui: &ReaderWindow, me: &Ui) {
        let downloaded = crate::recite_model::folder(&me.profile);
        let mut root = model_root(Some(me.profile.clone()));
        if me.damaged && root.as_ref() == Some(&downloaded) {
            // Offer the download again; it replaces only what is damaged.
            root = None;
            ui.set_recite_model_note(
                if ui.get_arabic() {
                    "ملفات النموذج على هذا الجهاز تالفة. نزّله مرة أخرى لإصلاحها."
                } else {
                    "The model's files on this device are damaged. Download it again to repair them."
                }
                .into(),
            );
        }
        ui.set_recite_installed(root.is_some());
        ui.set_recite_removable(
            root.is_some_and(|root| root == downloaded)
                && crate::recite_model::installed(&downloaded),
        );
        ui.set_recite_model_size(
            crate::recite_model::size_label(crate::recite_model::TOTAL_BYTES).into(),
        );
    }

    /// Options: download, cancel, remove, and turning Recite off.
    fn wire_model(ui: &ReaderWindow, inner: &Rc<RefCell<Ui>>) {
        Self::show_model(ui, &inner.borrow());
        {
            let (weak, inner) = (ui.as_weak(), inner.clone());
            ui.on_recite_download(move || {
                let Some(ui) = weak.upgrade() else { return };
                if inner.borrow().download.is_some() {
                    return;
                }
                let folder = crate::recite_model::folder(&inner.borrow().profile);
                let download = crate::recite_model::Download::start(folder);
                ui.set_recite_model_note("".into());
                ui.set_recite_download_progress(0.);
                ui.set_recite_downloading(true);
                let timer = inner.borrow().download_timer.clone();
                let (weak, watched, stop) =
                    (ui.as_weak(), Rc::downgrade(&inner), Rc::downgrade(&timer));
                timer.start(
                    slint::TimerMode::Repeated,
                    Duration::from_millis(200),
                    move || {
                        let (Some(ui), Some(watched)) = (weak.upgrade(), watched.upgrade()) else {
                            return;
                        };
                        let Ok(mut me) = watched.try_borrow_mut() else {
                            return;
                        };
                        let Some(download) = &me.download else {
                            return;
                        };
                        ui.set_recite_download_progress(download.progress());
                        let Some(outcome) = download.finished() else {
                            return;
                        };
                        me.download = None;
                        if let Some(timer) = stop.upgrade() {
                            timer.stop();
                        }
                        ui.set_recite_downloading(false);
                        let arabic = ui.get_arabic();
                        if outcome.is_ok() {
                            me.damaged = false;
                        }
                        if let Err(error) = outcome {
                            ui.set_recite_model_note(
                                if error == "Download cancelled" {
                                    if arabic { "أُلغي التنزيل." } else { "Download cancelled." }
                                        .to_string()
                                } else if arabic {
                                    format!("تعذّر تنزيل النموذج: {error}. تحقق من الاتصال ثم حاول مرة أخرى.")
                                } else {
                                    format!("The model could not be downloaded: {error}. Check the connection and try again.")
                                }
                                .into(),
                            );
                        }
                        Self::show_model(&ui, &me);
                    },
                );
                inner.borrow_mut().download = Some(download);
            });
        }
        {
            let inner = inner.clone();
            ui.on_recite_download_cancel(move || {
                if let Some(download) = &inner.borrow().download {
                    download.cancel();
                }
            });
        }
        {
            let (weak, inner) = (ui.as_weak(), inner.clone());
            ui.on_recite_remove(move || {
                let Some(ui) = weak.upgrade() else { return };
                let mut me = inner.borrow_mut();
                if me.active || me.download.is_some() {
                    return;
                }
                // The session thread holds the model in memory; it ends when
                // its command channel closes.
                me.cancel_start(&ui);
                me.damaged = false;
                me.worker = None;
                me.reference = None;
                let folder = crate::recite_model::folder(&me.profile);
                if let Err(error) = crate::recite_model::remove(&folder) {
                    ui.set_recite_model_note(
                        if ui.get_arabic() {
                            format!("تعذّر حذف النموذج: {error}")
                        } else {
                            format!("The model could not be removed: {error}")
                        }
                        .into(),
                    );
                } else {
                    ui.set_recite_model_note("".into());
                }
                Self::show_model(&ui, &me);
            });
        }
        {
            let (weak, inner) = (ui.as_weak(), inner.clone());
            ui.on_recite_enabled_changed(move || {
                let Some(ui) = weak.upgrade() else { return };
                if ui.get_recite_enabled() {
                    Self::show_model(&ui, &inner.borrow());
                    return;
                }
                let mut me = inner.borrow_mut();
                if let Some(download) = &me.download {
                    download.cancel();
                }
                // Turned off: give back the memory the model was using.
                if me.active {
                    me.send(Command::Stop);
                } else {
                    me.cancel_start(&ui);
                    me.worker = None;
                    me.reference = None;
                }
                ui.set_recite_model_note("".into());
            });
        }
    }

    fn bring_into_view(
        ui: &ReaderWindow,
        state: &Rc<RefCell<State>>,
        queue: &Queue,
        key: (u32, u32),
    ) {
        let mut s = state.borrow_mut();
        s.reference_generation = s.reference_generation.wrapping_add(1).max(1);
        queue.push(Task::Resolve(
            s.reference_generation,
            key,
            0,
            ui.get_arabic(),
            ResolveKind::Recitation,
        ));
    }

    /// Whether the page shows this session: while listening, and afterwards for
    /// as long as Recite stays open.
    fn marks_shown(ui: &ReaderWindow, me: &Ui) -> bool {
        me.active || (ui.get_recite_open() && (!me.rows.is_empty() || me.finished))
    }

    /// Hand the current view to the renderer and redraw the page.
    fn publish(
        ui: &ReaderWindow,
        state: &Rc<RefCell<State>>,
        queue: &Queue,
        inner: &Rc<RefCell<Ui>>,
    ) {
        let me = inner.borrow();
        let on = Self::marks_shown(ui, &me);
        recite_view::publish(on.then(|| {
            let mut view = me.view.clone();
            // Words stay hidden only while listening.
            view.hide = view.hide && me.active;
            Arc::new(view)
        }));
        drop(me);
        {
            let mut s = state.borrow_mut();
            s.recite_generation = if on {
                s.recite_generation.wrapping_add(1).max(1)
            } else {
                0
            };
        }
        crate::request_render(ui, state, queue);
    }

    fn poll(ui: &ReaderWindow, state: &Rc<RefCell<State>>, queue: &Queue, inner: &Rc<RefCell<Ui>>) {
        let arabic = ui.get_arabic();
        let mut changed = false;
        let mut rows_changed = false;
        let mut follow: Option<(u32, u32)> = None;
        let mut error: Option<String> = None;
        let mut new_status: Option<String> = None;
        loop {
            let update = match inner.borrow().worker.as_ref().map(|w| w.updates.try_recv()) {
                Some(Ok(update)) => update,
                _ => break,
            };
            let mut me = inner.borrow_mut();
            match update {
                Update::Ready(reference) => {
                    me.reference = Some(reference.clone());
                    if let Some((surah, ayah)) = me.waiting.take() {
                        let near = reference.ayah_start(surah, ayah);
                        me.begin(near);
                    }
                }
                // Cancelled just as the microphone opened; its Stop is on the way.
                Update::Started(id) if id != me.session => {}
                Update::Started(_) => {
                    chime(true);
                    me.active = true;
                    ui.set_recite_loading(false);
                    ui.set_recite_active(true);
                    changed = true;
                }
                // Left over from a cancelled start.
                Update::Located(_) | Update::Event(_) | Update::Level(_) | Update::Stopped
                    if !me.active => {}
                Update::Located(word) => {
                    let Some(reference) = me.reference.clone() else {
                        continue;
                    };
                    me.locating = false;
                    me.lost = false;
                    me.view.start = word;
                    me.view.end = reference.words.len();
                    me.view.revealed = word;
                    me.view.current = Some(word);
                    let w = &reference.words[word];
                    let key = (w.surah, w.ayah);
                    me.shown_ayah = Some(key);
                    follow = Some(key);
                    let name = surah_name(&state.borrow(), w.surah, arabic);
                    ui.set_recite_title(
                        if arabic {
                            format!("تسميع {name} من الآية {}", w.ayah)
                        } else {
                            format!("Reciting {name} from {}:{}", w.surah, w.ayah)
                        }
                        .into(),
                    );
                    changed = true;
                }
                Update::Stopped => {
                    chime(false);
                    me.active = false;
                    ui.set_recite_active(false);
                    ui.set_recite_level(0.);
                    me.view.current = None;
                    changed = true;
                    // Turned off in Options while listening: free the model.
                    if !ui.get_recite_enabled() {
                        me.worker = None;
                        me.reference = None;
                    }
                }
                Update::Level(level) => ui.set_recite_level(level),
                Update::Saved(result) => {
                    // A short note that clears itself; the folder is in the README
                    // and the button's tooltip.
                    let previous = me.last_status.clone();
                    ui.set_recite_status(
                        match result {
                            Ok(_) => {
                                if arabic {
                                    "✓ حُفظت الجلسة (Documents, Quran Recite)".to_string()
                                } else {
                                    "✓ Session saved (Documents, Quran Recite)".to_string()
                                }
                            }
                            Err(error) => error,
                        }
                        .into(),
                    );
                    let weak = ui.as_weak();
                    slint::Timer::single_shot(Duration::from_secs(5), move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_recite_status(previous.into());
                        }
                    });
                }
                Update::Damaged => {
                    me.damaged = true;
                    Self::show_model(ui, &me);
                }
                Update::Error(english, in_arabic, detail) => {
                    me.active = false;
                    me.waiting = None;
                    me.view.current = None;
                    ui.set_recite_loading(false);
                    ui.set_recite_active(false);
                    ui.set_recite_level(0.);
                    let message = if arabic { in_arabic } else { english };
                    error = Some(if detail.is_empty() {
                        format!("{message}.")
                    } else {
                        format!("{message}: {detail}")
                    });
                    changed = true;
                }
                Update::Event(event) => {
                    let Some(reference) = me.reference.clone() else {
                        continue;
                    };
                    match event {
                        Event::Heard { word } => {
                            me.view.revealed = me.view.revealed.max(word + 1);
                            changed = true;
                        }
                        Event::Word {
                            word,
                            status,
                            heard,
                            slips,
                            said,
                        } => {
                            me.view.revealed = me.view.revealed.max(word + 1);
                            me.view.current = Some(word + 1).filter(|w| *w < me.view.end);
                            me.lost = false;
                            let earlier = me.view.marks.get(&word).copied();
                            // A new judgement never silently erases an earlier
                            // mistake: right this time makes it "corrected",
                            // unclear this time leaves it as it was.
                            let status = match (earlier, status) {
                                (Some(Mark::Wrong | Mark::Skipped), Status::Correct) => {
                                    Status::Corrected
                                }
                                (Some(Mark::Wrong), Status::Unclear) => Status::Wrong,
                                (Some(Mark::Skipped), Status::Unclear) => Status::Skipped,
                                (Some(Mark::Hinted), Status::Correct | Status::Unclear) => {
                                    Status::Hinted
                                }
                                (Some(Mark::Corrected), Status::Correct | Status::Unclear) => {
                                    Status::Corrected
                                }
                                _ => status,
                            };
                            let fresh = Detail {
                                status,
                                heard: heard.clone(),
                                slips,
                                said,
                            };
                            // Keep what went wrong: a later correct or unclear
                            // pass does not replace the record of a mistake.
                            let keeps = matches!(
                                earlier,
                                Some(Mark::Wrong | Mark::Skipped | Mark::Corrected)
                            ) && !matches!(status, Status::Wrong | Status::Skipped);
                            if !keeps || !me.details.contains_key(&word) {
                                me.details.insert(word, fresh.clone());
                            }
                            ui.set_recite_details(true);
                            let keep_detail = earlier.is_some()
                                && matches!(
                                    status,
                                    Status::Wrong | Status::Skipped | Status::Hinted
                                )
                                && heard.is_empty();
                            let mark = match status {
                                Status::Wrong => Some(Mark::Wrong),
                                Status::Skipped => Some(Mark::Skipped),
                                Status::Hinted => Some(Mark::Hinted),
                                Status::Corrected => Some(Mark::Corrected),
                                Status::Correct | Status::Unclear => None,
                            };
                            if matches!(status, Status::Correct | Status::Corrected) {
                                me.correct += 1;
                            }
                            match mark {
                                Some(mark) => {
                                    me.view.marks.insert(word, mark);
                                }
                                None => {
                                    me.view.marks.remove(&word);
                                }
                            }
                            // The review list: add, update or withdraw this word.
                            let detail = match status {
                                Status::Wrong => summary(&reference, &fresh, arabic),
                                Status::Skipped => {
                                    if arabic {
                                        "لم تُسمع".into()
                                    } else {
                                        "not heard".into()
                                    }
                                }
                                Status::Hinted => {
                                    if arabic {
                                        "طُلب تلقينها".into()
                                    } else {
                                        "revealed as a hint".into()
                                    }
                                }
                                Status::Corrected => {
                                    if arabic {
                                        "صُحّحت في المحاولة الثانية".into()
                                    } else {
                                        "right on the second try".into()
                                    }
                                }
                                _ => String::new(),
                            };
                            let existing = me.rows.iter().position(|r| r.word == word);
                            match (mark, existing) {
                                (Some(mark), Some(i)) => {
                                    me.rows[i].mark = mark;
                                    if !keep_detail {
                                        me.rows[i].detail = detail;
                                    }
                                    rows_changed = true;
                                }
                                (Some(mark), None) => {
                                    me.rows.push(Row { word, mark, detail });
                                    rows_changed = true;
                                }
                                _ => {}
                            }
                            let w = &reference.words[word];
                            let key = (w.surah, w.ayah);
                            if me.shown_ayah != Some(key) {
                                me.shown_ayah = Some(key);
                                follow = Some(key);
                            }
                            changed = true;
                        }
                        Event::Withdrawn { word } => {
                            me.view.marks.remove(&word);
                            if let Some(i) = me.rows.iter().position(|r| r.word == word) {
                                me.rows.remove(i);
                                rows_changed = true;
                            }
                            changed = true;
                        }
                        Event::Rewind { word } | Event::Found { word } => {
                            me.lost = false;
                            me.view.current = Some(word);
                            changed = true;
                        }
                        Event::Lost { word } => {
                            me.lost = true;
                            me.view.current = Some(word);
                            changed = true;
                        }
                        Event::Finished => {
                            me.finished = true;
                            me.view.current = None;
                            me.send(Command::Stop);
                            changed = true;
                        }
                    }
                }
            }
        }
        let me = inner.borrow();
        if rows_changed {
            let rows: Vec<ReciteRow> = me
                .rows
                .iter()
                .filter_map(|row| {
                    let reference = me.reference.as_ref()?;
                    let w = &reference.words[row.word];
                    Some(ReciteRow {
                        kind: match row.mark {
                            Mark::Wrong => 0,
                            Mark::Skipped => 1,
                            Mark::Hinted => 2,
                            Mark::Corrected => 3,
                        },
                        place: format!("{}:{}", w.surah, w.ayah).into(),
                        word: w.text.clone().into(),
                        detail: row.detail.clone().into(),
                    })
                })
                .collect();
            let mistakes = me
                .rows
                .iter()
                .filter(|r| matches!(r.mark, Mark::Wrong | Mark::Skipped))
                .count();
            ui.set_recite_mistakes(mistakes as i32);
            ui.set_recite_rows(ModelRc::new(VecModel::from(rows)));
        }
        if changed && !me.active && ui.get_recite_mistakes() > 0 && !ui.get_recite_active() {
            // A finished session opens its review list.
            ui.set_recite_list_open(true);
        }
        if changed {
            ui.set_recite_lost(me.lost);
            ui.set_recite_finished(me.finished);
            ui.set_recite_correct(me.correct as i32);
            let next = me
                .view
                .current
                .and_then(|w| me.reference.as_ref().map(|r| &r.words[w]));
            if let (Some(w), Some(reference)) = (next, &me.reference)
                && !me.locating
            {
                let count = state
                    .borrow()
                    .surahs
                    .iter()
                    .find(|s| s.id == w.surah)
                    .map_or(w.ayah, |s| s.verses_count);
                let first = reference.ayah_start(w.surah, 1).unwrap_or(0);
                let end = reference
                    .ayah_start(w.surah + 1, 1)
                    .unwrap_or(reference.words.len());
                let at = me.view.current.unwrap_or(first);
                ui.set_recite_progress(
                    at.saturating_sub(first) as f32 / end.saturating_sub(first).max(1) as f32,
                );
                ui.set_recite_place(
                    if arabic {
                        format!("الآية {} من {count}", w.ayah)
                    } else {
                        format!("Ayah {} of {count}", w.ayah)
                    }
                    .into(),
                );
            }
            let mistakes = ui.get_recite_mistakes();
            let status = match (me.finished, me.lost, me.active, next) {
                (false, _, true, _) if me.locating => {
                    if arabic {
                        "أستمع… اتلُ من أي موضع".to_string()
                    } else {
                        "Listening… recite from anywhere".to_string()
                    }
                }
                (true, ..) => {
                    if arabic {
                        format!(
                            "انتهى التسميع · {} كلمة سُمعت · {} للمراجعة",
                            me.correct, mistakes
                        )
                    } else {
                        format!(
                            "Finished · {} words heard · {} to review",
                            me.correct, mistakes
                        )
                    }
                }
                (_, true, _, Some(w)) => {
                    if arabic {
                        format!(
                            "لم أتابع موضعك. أكمل من {}:{} أو اطلب تلقينًا",
                            w.surah, w.ayah
                        )
                    } else {
                        format!(
                            "Lost your place. Continue from {}:{}, or ask for a hint",
                            w.surah, w.ayah
                        )
                    }
                }
                (_, _, true, Some(w)) => {
                    if arabic {
                        format!(
                            "أستمع… {} كلمة سُمعت · الآية {}:{}",
                            me.correct, w.surah, w.ayah
                        )
                    } else {
                        format!(
                            "Listening… {} words heard · now at {}:{}",
                            me.correct, w.surah, w.ayah
                        )
                    }
                }
                (_, _, false, _) => {
                    if arabic {
                        format!("متوقف · {} كلمة سُمعت · {} للمراجعة", me.correct, mistakes)
                    } else {
                        format!(
                            "Stopped · {} words heard · {} to review",
                            me.correct, mistakes
                        )
                    }
                }
                _ => String::new(),
            };
            if let Some(error) = error {
                ui.set_recite_status(error.into());
            } else if !status.is_empty() {
                ui.set_recite_status(status.clone().into());
                new_status = Some(status);
            }
        }
        drop(me);
        if let Some(status) = new_status {
            inner.borrow_mut().last_status = status;
        }
        if changed || rows_changed {
            Self::publish(ui, state, queue, inner);
        }
        if let Some(key) = follow {
            Self::bring_into_view(ui, state, queue, key);
        }
    }
}
