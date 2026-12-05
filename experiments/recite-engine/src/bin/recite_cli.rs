//! Test tool: run recitation audio files through the listener and tracker.
//!   recite-cli <model-dir> <ref-v2.json> decode <audio>...
//!   recite-cli <model-dir> <ref-v2.json> follow <surah:ayah> <audio>...
//!   recite-cli <model-dir> <ref-v2.json> live <surah:ayah> [recordings-dir]   (feature `live`)
use recite_engine::{
    audio_file::load,
    listener::{Listener, Phoneme, Result},
    reference::Reference,
    tracker::{Event, Tracker},
};
use std::path::{Path, PathBuf};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 4 {
        return Err("usage: recite-cli <model-dir> <ref-v2.json> decode|follow ...".into());
    }
    let model_dir = PathBuf::from(&args[0]);
    let reference = Reference::open(Path::new(&args[1]))?;
    let mut listener = Listener::open(
        &model_dir.join("model.onnx"),
        &model_dir.join("manifest.json"),
        2,
    )?;
    match args[2].as_str() {
        "decode" => {
            for file in &args[3..] {
                let audio = load(Path::new(file))?;
                listener.reset()?;
                let started = std::time::Instant::now();
                let mut heard: Vec<Phoneme> = Vec::new();
                for chunk in audio.chunks(1600) {
                    heard.extend(listener.push(chunk)?);
                }
                heard.extend(listener.finish()?);
                let ids: Vec<u8> = heard.iter().map(|p| p.id).collect();
                println!(
                    "{file}\n  {:.1}s audio in {:.2}s\n  {}",
                    audio.len() as f32 / 16_000.0,
                    started.elapsed().as_secs_f32(),
                    reference.decode(&ids)
                );
            }
        }
        "follow" => {
            let (surah, ayah) = args[3].split_once(':').ok_or("start must be surah:ayah")?;
            let start = reference
                .ayah_start(surah.parse()?, ayah.parse()?)
                .ok_or("Unknown ayah")?;
            let verbose = std::env::var_os("RECITE_VERBOSE").is_some();
            let mut tracker = Tracker::new(&reference, start, reference.words.len());
            let mut flagged = 0;
            let mut print = |events: Vec<Event>, reference: &Reference| {
                for event in events {
                    match &event {
                        Event::Heard { .. } if !verbose => {}
                        Event::Word { status, .. } if !verbose && !status.is_mistake() => {}
                        _ => {
                            if matches!(&event, Event::Word { status, .. } if status.is_mistake()) {
                                flagged += 1;
                            }
                            println!("  {}", event.describe(reference));
                        }
                    }
                }
            };
            listener.reset()?;
            for file in &args[4..] {
                let audio = load(Path::new(file))?;
                if verbose {
                    println!("{file}");
                }
                for chunk in audio.chunks(1600) {
                    let heard = listener.push(chunk)?;
                    if verbose && !heard.is_empty() {
                        let ids: Vec<u8> = heard.iter().map(|p| p.id).collect();
                        println!("    + {}", reference.decode(&ids));
                    }
                    let events = tracker.push(&heard, listener.voiced(), listener.frames());
                    print(events, &reference);
                }
            }
            let heard = listener.finish()?;
            let events = tracker.push(&heard, listener.voiced(), listener.frames() + 50);
            print(events, &reference);
            let word = &reference.words[tracker.position().min(reference.words.len() - 1)];
            println!(
                "  finished before {}:{} word {}; {flagged} flagged",
                word.surah, word.ayah, word.index
            );
        }
        "confusions" => {
            // How the listener's phonemes differ from the reference on correct
            // recitation: recite-cli <model> <ref> confusions <clips-dir>
            let mut pairs: std::collections::HashMap<(u8, u8), u32> = Default::default();
            let mut expected_total: std::collections::HashMap<u8, u32> = Default::default();
            let (mut clips, mut errors, mut total) = (0, 0u32, 0u32);
            for entry in std::fs::read_dir(&args[3])? {
                let path = entry?.path();
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let Some((_, code)) = stem.rsplit_once('-') else {
                    continue;
                };
                if code.len() != 6 {
                    continue;
                }
                let (Ok(surah), Ok(ayah)) = (code[..3].parse::<u32>(), code[3..].parse::<u32>())
                else {
                    continue;
                };
                let Some(from) = reference.ayah_start(surah, ayah) else {
                    continue;
                };
                let count = reference.ayahs.iter().find(|a| a.2 == from).unwrap().3;
                let audio = load(&path)?;
                listener.reset()?;
                let mut heard: Vec<Phoneme> = Vec::new();
                for chunk in audio.chunks(1600) {
                    heard.extend(listener.push(chunk)?);
                }
                heard.extend(listener.finish()?);
                let tracker = Tracker::new(&reference, from, from + count);
                let edits = tracker.edits(&heard);
                clips += 1;
                for (i, &(e, h)) in edits.iter().enumerate() {
                    let repeat = i > 0 && e != 0 && edits[i - 1].0 == e && h == 0;
                    if e != 0 {
                        *expected_total.entry(e).or_default() += 1;
                        total += 1;
                    }
                    if e != h && !repeat {
                        *pairs.entry((e, h)).or_default() += 1;
                        errors += 1;
                    }
                }
            }
            println!(
                "{clips} clips, {total} expected phonemes, {errors} differences ({:.1}%)",
                errors as f32 * 100.0 / total.max(1) as f32
            );
            let mut list: Vec<_> = pairs.into_iter().collect();
            list.sort_by_key(|x| std::cmp::Reverse(x.1));
            let show = |p: u8| {
                if p == 0 {
                    "-".to_string()
                } else {
                    reference.decode(&[p])
                }
            };
            for ((e, h), n) in list.into_iter().take(80) {
                let base = if e == 0 { total } else { expected_total[&e] };
                println!(
                    "  {} -> {}  {n:>5}  ({:.1}%)",
                    show(e),
                    show(h),
                    n as f32 * 100.0 / base as f32
                );
            }
        }
        #[cfg(feature = "live")]
        "live" => live(&mut listener, &reference, &args[3..])?,
        "anywhere" => {
            // recite-cli <model> <ref> anywhere <audio>... : find the place, then follow.
            let reference = std::sync::Arc::new(Reference::open(Path::new(&args[1]))?);
            let locator = std::sync::Arc::new(recite_engine::locate::Locator::new(&reference));
            let mut follower =
                recite_engine::follow::Follower::new(reference.clone(), locator, None);
            listener.reset()?;
            let mut flagged = 0;
            let mut judged = 0;
            let mut show =
                |out: Vec<recite_engine::follow::Followed>, reference: &Reference| {
                    for item in out {
                        match item {
                            recite_engine::follow::Followed::Located { word } => {
                                let w = &reference.words[word];
                                println!("  located at {}:{} word {}", w.surah, w.ayah, w.index);
                            }
                            recite_engine::follow::Followed::Event(Event::Word {
                                status, ..
                            }) if !status.is_mistake() => judged += 1,
                            recite_engine::follow::Followed::Event(Event::Heard { .. }) => {}
                            recite_engine::follow::Followed::Event(event) => {
                                if matches!(&event, Event::Word { .. }) {
                                    flagged += 1;
                                    judged += 1;
                                }
                                println!("  {}", event.describe(reference));
                            }
                        }
                    }
                };
            for file in &args[3..] {
                let audio = load(Path::new(file))?;
                for chunk in audio.chunks(1600) {
                    let heard = listener.push(chunk)?;
                    let out = follower.push(&heard, listener.voiced(), listener.frames());
                    show(out, &reference);
                }
            }
            let heard = listener.finish()?;
            let out = follower.push(&heard, listener.voiced(), listener.frames() + 60);
            show(out, &reference);
            println!("  {judged} words judged, {flagged} flagged");
        }
        "highlight" => {
            // recite-cli <model> <ref> highlight <audio>... : replay like the
            // reader (locate, then follow) and compare the word the reader
            // underlines with the word whose sounds are heard at that moment.
            let reference = std::sync::Arc::new(Reference::open(Path::new(&args[1]))?);
            let locator = std::sync::Arc::new(recite_engine::locate::Locator::new(&reference));
            let verbose = std::env::var_os("RECITE_VERBOSE").is_some();
            for file in &args[3..] {
                let mut follower =
                    recite_engine::follow::Follower::new(reference.clone(), locator.clone(), None);
                listener.reset()?;
                let audio = load(Path::new(file))?;
                let mut heard_all: Vec<Phoneme> = Vec::new();
                // (frame, highlighted word) whenever the highlight changes.
                let mut changes: Vec<(u32, Option<usize>)> = Vec::new();
                let mut current: Option<usize> = None;
                let mut start = None;
                // (frame, last word shown) whenever the reader reveals more.
                let mut reveals: Vec<(u32, usize)> = Vec::new();
                let mut view = (0usize, 0usize);
                // For each highlight change made by a judgement: frames since the
                // last confident phoneme, and the share of those frames with sound.
                let mut judged_at: Vec<(usize, u32, f32)> = Vec::new();
                let mut apply = |out: Vec<recite_engine::follow::Followed>,
                                 now: u32,
                                 info: (u32, f32),
                                 current: &mut Option<usize>,
                                 start: &mut Option<usize>| {
                    use recite_engine::follow::Followed;
                    for item in out {
                        let judged = matches!(item, Followed::Event(Event::Word { .. }));
                        // The reader's hide view: words in [view start, revealed)
                        // are shown, and everything before the view start.
                        // Recorded as the first hidden word after the start.
                        let (mut vstart, mut revealed) = view;
                        match &item {
                            Followed::Located { word } => {
                                vstart = *word;
                                revealed = *word;
                            }
                            Followed::Event(Event::Heard { word } | Event::Word { word, .. }) => {
                                revealed = revealed.max(word + 1);
                            }
                            _ => {}
                        }
                        if (vstart, revealed) != view {
                            view = (vstart, revealed);
                            if verbose && matches!(item, Followed::Located { .. }) {
                                println!(
                                    "  {:>7.2}s located: view starts at {vstart}",
                                    now as f32 * 0.04
                                );
                            }
                            reveals.push((now, vstart.max(revealed)));
                        }
                        let next = match item {
                            Followed::Located { word } => {
                                start.get_or_insert(word);
                                Some(word)
                            }
                            Followed::Event(event) => match event {
                                Event::Word { word, .. } => Some(word + 1),
                                Event::Rewind { word }
                                | Event::Found { word }
                                | Event::Lost { word } => Some(word),
                                Event::Finished => None,
                                _ => continue,
                            },
                        };
                        if next != *current {
                            *current = next;
                            if judged {
                                judged_at.push((changes.len(), info.0, info.1));
                            }
                            changes.push((now, next));
                        }
                    }
                };
                let mut last_end = 0u32;
                for chunk in audio.chunks(1600) {
                    let heard = listener.push(chunk)?;
                    heard_all.extend(heard.iter().copied());
                    let now = listener.frames();
                    if let Some(p) = heard.iter().rev().find(|p| p.conf >= 0.3) {
                        last_end = p.end;
                    }
                    let silence = now.saturating_sub(last_end);
                    let voiced = listener.voiced();
                    let from = (last_end as usize + 1).min(voiced.len());
                    let sound = voiced[from..].iter().filter(|a| a.voiced).count() as f32
                        / (voiced.len() - from).max(1) as f32;
                    let out = follower.push(&heard, voiced, now);
                    apply(out, now, (silence, sound), &mut current, &mut start);
                }
                let heard = listener.finish()?;
                heard_all.extend(heard.iter().copied());
                let now = listener.frames();
                let out = follower.push(&heard, listener.voiced(), now + 60);
                apply(out, now, (0, 0.0), &mut current, &mut start);
                let Some(start) = start else {
                    println!("{file}: not located");
                    continue;
                };
                // Where each word really was, from aligning the whole recording.
                let confident: Vec<Phoneme> =
                    heard_all.into_iter().filter(|p| p.conf >= 0.3).collect();
                let offline = Tracker::located(&reference, start, reference.words.len());
                let spans = offline.word_spans(&confident);
                // The word being said at frame t: the one whose span holds t,
                // or, in a gap, the one said last.
                let said_at = |t: u32| -> Option<usize> {
                    let mut last = None;
                    for &(w, a, b) in &spans {
                        if a <= t && t <= b {
                            return Some(w);
                        }
                        if b < t {
                            last = Some(w);
                        }
                    }
                    last
                };
                let mut offsets: std::collections::BTreeMap<i64, usize> = Default::default();
                // Frames the highlight spends at each offset.
                let mut time: std::collections::BTreeMap<i64, u32> = Default::default();
                for (i, &(t, word)) in changes.iter().enumerate() {
                    let until = changes.get(i + 1).map_or(now, |c| c.0);
                    let (Some(word), Some(said)) = (word, said_at(t)) else {
                        continue;
                    };
                    let off = word as i64 - said as i64;
                    *offsets.entry(off).or_default() += 1;
                    for f in t..until {
                        if let Some(s) = said_at(f) {
                            *time.entry(word as i64 - s as i64).or_default() += 1;
                        }
                    }
                    if verbose {
                        let w = &reference.words[word];
                        let s = &reference.words[said];
                        println!(
                            "  {:>7.2}s highlight {}:{}.{} {}   saying {}:{}.{} {}   ({off:+})",
                            t as f32 * 0.04,
                            w.surah,
                            w.ayah,
                            w.index,
                            w.text,
                            s.surah,
                            s.ayah,
                            s.index,
                            s.text
                        );
                    }
                }
                let mut shown_time: std::collections::BTreeMap<i64, u32> = Default::default();
                for (i, &(t, word)) in reveals.iter().enumerate() {
                    let until = reveals.get(i + 1).map_or(now, |c| c.0);
                    if verbose
                        && std::env::var_os("RECITE_SHOWN").is_some()
                        && let Some(s) = said_at(t)
                    {
                        let w = &reference.words[word - 1];
                        let x = &reference.words[s];
                        println!(
                            "  {:>7.2}s shown up to {}:{}.{} {}   saying {}:{}.{} {}   ({:+})",
                            t as f32 * 0.04,
                            w.surah,
                            w.ayah,
                            w.index,
                            w.text,
                            x.surah,
                            x.ayah,
                            x.index,
                            x.text,
                            word as i64 - 1 - s as i64
                        );
                    }
                    for f in t..until {
                        if let Some(s) = said_at(f) {
                            *shown_time.entry(word as i64 - 1 - s as i64).or_default() += 1;
                        }
                    }
                }
                let shown_total: u32 = shown_time.values().sum();
                // Judgements made after a "pause" (no phoneme for 18+ frames).
                let after_pause: Vec<_> = judged_at.iter().filter(|j| j.1 >= 18).collect();
                let still_voiced = after_pause.iter().filter(|j| j.2 >= 0.6).count();
                println!(
                    "  judgements moving the highlight: {}; after 18+ frames without a phoneme: {}; of those with sound in most of the gap: {}",
                    judged_at.len(),
                    after_pause.len(),
                    still_voiced
                );
                if verbose {
                    for &&(i, silence, sound) in &after_pause {
                        let (t, word) = changes[i];
                        let Some(word) = word else { continue };
                        let judged = &reference.words[word - 1];
                        println!(
                            "    {:>7.2}s judged {}:{}.{} {} after {silence} quiet frames, sound in {:.0}% of them",
                            t as f32 * 0.04,
                            judged.surah,
                            judged.ayah,
                            judged.index,
                            judged.text,
                            sound * 100.0
                        );
                    }
                }
                let total: u32 = time.values().sum();
                println!(
                    "{file}: {} highlight changes, {} words aligned",
                    changes.len(),
                    spans.len()
                );
                println!(
                    "  last word shown, share of time: {}",
                    shown_time
                        .iter()
                        .map(|(k, v)| format!(
                            "{k:+}: {:.0}%",
                            *v as f32 * 100.0 / shown_total.max(1) as f32
                        ))
                        .collect::<Vec<_>>()
                        .join("  ")
                );
                println!("  at each change (highlighted minus being said): {offsets:?}");
                println!(
                    "  share of time: {}",
                    time.iter()
                        .map(|(k, v)| format!(
                            "{k:+}: {:.0}%",
                            *v as f32 * 100.0 / total.max(1) as f32
                        ))
                        .collect::<Vec<_>>()
                        .join("  ")
                );
            }
        }
        "reveal-point" => {
            // recite-cli <model> <ref> reveal-point <surah:ayah> <words>: feed the
            // reference sounds one phoneme at a time (three frames each) and
            // report, per word, how many of its own sounds had been heard when
            // it was uncovered and when the underline moved onto it.
            let (surah, ayah) = args[3].split_once(':').ok_or("start must be surah:ayah")?;
            let start = reference
                .ayah_start(surah.parse()?, ayah.parse()?)
                .ok_or("Unknown ayah")?;
            let count: usize = args.get(4).map_or(Ok(30), |c| c.parse())?;
            let mut tracker = Tracker::new(&reference, start, reference.words.len());
            let voiced = vec![
                recite_engine::listener::Activity {
                    voiced: true,
                    ..Default::default()
                };
                200_000
            ];
            let mut frame = 0u32;
            let mut shown_at: Vec<Option<(usize, usize)>> = vec![None; count];
            let mut current_at: Vec<Option<(usize, usize)>> = vec![None; count];
            let mut histogram: std::collections::BTreeMap<String, usize> = Default::default();
            for w in 0..count {
                let sounds = reference.words[start + w].connected.clone();
                for (k, &id) in sounds.iter().enumerate() {
                    let p = Phoneme {
                        id,
                        start: frame,
                        end: frame + 2,
                        conf: 0.95,
                    };
                    frame += 3;
                    for event in tracker.push(&[p], &voiced, frame) {
                        match event {
                            Event::Heard { word } if word >= start && word < start + count => {
                                shown_at[word - start].get_or_insert((w, k + 1));
                            }
                            Event::Word { word, .. }
                                if word + 1 >= start && word + 1 < start + count =>
                            {
                                current_at[word + 1 - start].get_or_insert((w, k + 1));
                            }
                            _ => {}
                        }
                    }
                }
            }
            for w in 0..count {
                let word = &reference.words[start + w];
                let n = word.connected.len();
                let describe = |at: Option<(usize, usize)>| match at {
                    Some((at, k)) if at == w => format!("after {k}/{n} of its sounds"),
                    Some((at, k)) => format!("{k} sounds into word {:+}", at as i64 - w as i64),
                    None => "never".into(),
                };
                let shown = describe(shown_at[w]);
                let key = match shown_at[w] {
                    Some((at, k)) if at == w => {
                        format!("{:>3}% of the word", (k * 100 / n) / 10 * 10)
                    }
                    Some((at, _)) => format!("{:+} words", at as i64 - w as i64),
                    None => "never".into(),
                };
                *histogram.entry(key).or_default() += 1;
                println!(
                    "  {}:{}.{} {}  shown {}; underlined {}",
                    word.surah,
                    word.ayah,
                    word.index,
                    word.text,
                    shown,
                    describe(current_at[w])
                );
            }
            println!("  uncovered when: {histogram:?}");
        }
        "locate" => {
            // recite-cli <model> <ref> locate <audio>... : where each recording is from.
            let locator = recite_engine::locate::Locator::new(&reference);
            for file in &args[3..] {
                let audio = load(Path::new(file))?;
                listener.reset()?;
                let mut heard: Vec<u8> = Vec::new();
                let mut answer = None;
                let mut seconds = 0.0;
                for (k, chunk) in audio.chunks(1600).enumerate() {
                    heard.extend(
                        listener
                            .push(chunk)?
                            .iter()
                            .filter(|p| p.conf >= 0.3)
                            .map(|p| p.id),
                    );
                    if answer.is_none() {
                        let started = std::time::Instant::now();
                        if let recite_engine::locate::Located::Found { word, .. } =
                            locator.locate(&heard, None)
                        {
                            let w = &reference.words[word];
                            answer = Some(format!(
                                "{}:{} word {} after {:.1}s of audio ({:.0} ms to search)",
                                w.surah,
                                w.ayah,
                                w.index,
                                (k + 1) as f32 * 0.1,
                                started.elapsed().as_secs_f32() * 1000.
                            ));
                            seconds = (k + 1) as f32 * 0.1;
                        }
                    }
                }
                let _ = seconds;
                println!("{file}: {}", answer.unwrap_or_else(|| "not located".into()));
            }
        }
        other => return Err(format!("Unknown command {other}").into()),
    }
    Ok(())
}

/// Follow the microphone. The session's audio is saved as a WAV file so that
/// anything the tracker gets wrong can be replayed with `follow`.
#[cfg(feature = "live")]
fn live(listener: &mut Listener, reference: &Reference, args: &[String]) -> Result<()> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use recite_engine::{resample::Resampler, tracker::Status};
    use std::io::Write;
    use std::sync::mpsc;

    let (surah, ayah) = args
        .first()
        .and_then(|s| s.split_once(':'))
        .ok_or("usage: live <surah:ayah> [recordings-dir]")?;
    let (surah, ayah): (u32, u32) = (surah.parse()?, ayah.parse()?);
    let start = reference.ayah_start(surah, ayah).ok_or("Unknown ayah")?;
    let end = reference
        .words
        .iter()
        .rposition(|w| w.surah == surah)
        .map_or(reference.words.len(), |i| i + 1);
    let device = cpal::default_host()
        .default_input_device()
        .ok_or("No microphone found")?;
    let config = device.default_input_config()?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    let (send, receive) = mpsc::channel::<Vec<f32>>();
    let failed = |error: cpal::Error| eprintln!("Microphone error: {error}");
    macro_rules! stream {
        ($t:ty, $scale:expr) => {{
            let send = send.clone();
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
        other => return Err(format!("Unsupported microphone format {other:?}").into()),
    };
    let (stop_send, stop) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        let _ = stop_send.send(());
    });
    let first = &reference.words[start];
    println!(
        "Listening on the default microphone ({:?} Hz). Recite from {}:{} ({} ...).",
        rate, surah, ayah, first.text
    );
    println!("Each word appears once it is judged. Press Enter to stop.\n");
    stream.play()?;
    listener.reset()?;
    let mut tracker = Tracker::new(reference, start, end);
    let mut resampler = Resampler::new(u32::from(rate), 16_000);
    let mut recorded: Vec<f32> = Vec::new();
    let mut log = String::new();
    let mut counts = [0usize; 6];
    let started = std::time::Instant::now();
    let mut done = false;
    while !done && stop.try_recv().is_err() {
        let Ok(chunk) = receive.recv_timeout(std::time::Duration::from_millis(200)) else {
            continue;
        };
        let mut samples = Vec::new();
        resampler.push(&chunk, &mut samples);
        recorded.extend_from_slice(&samples);
        let heard = listener.push(&samples)?;
        for event in tracker.push(&heard, listener.voiced(), listener.frames()) {
            let line = match &event {
                Event::Heard { .. } => continue,
                Event::Word {
                    word,
                    status,
                    heard,
                    said,
                    ..
                } => {
                    counts[*status as usize] += 1;
                    let w = &reference.words[*word];
                    let place = format!("{}:{}", w.surah, w.ayah);
                    match status {
                        Status::Correct => format!("   ok       {place:>7}  {}", w.text),
                        Status::Unclear => format!(
                            "   unclear  {place:>7}  {}   (not heard clearly; accepted)",
                            w.text
                        ),
                        Status::Corrected => format!(
                            "   fixed    {place:>7}  {}   (right on the second try)",
                            w.text
                        ),
                        Status::Hinted => format!("   hint     {place:>7}  {}", w.text),
                        Status::Skipped => format!("!! SKIPPED  {place:>7}  {}", w.text),
                        Status::Wrong => format!(
                            "!! WRONG    {place:>7}  {}   heard \"{}\"{}",
                            w.text,
                            reference.decode(heard),
                            said.map_or(String::new(), |s| format!(
                                "   sounds like {}",
                                reference.words[s].text
                            ))
                        ),
                    }
                }
                Event::Finished => {
                    done = true;
                    "-- end of the surah".to_string()
                }
                other => format!("-- {}", other.describe(reference)),
            };
            println!("{line}");
            log += &format!("{:7.2}s  {line}\n", started.elapsed().as_secs_f32());
        }
        std::io::stdout().flush()?;
    }
    drop(stream);
    println!(
        "\n{} correct, {} unclear, {} fixed on a second try, {} wrong, {} skipped.",
        counts[Status::Correct as usize],
        counts[Status::Unclear as usize],
        counts[Status::Corrected as usize],
        counts[Status::Wrong as usize],
        counts[Status::Skipped as usize]
    );
    if let Some(dir) = args.get(1) {
        std::fs::create_dir_all(dir)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let base = Path::new(dir).join(format!("live-{surah:03}{ayah:03}-{stamp}"));
        let data: Vec<u8> = recorded
            .iter()
            .flat_map(|&x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
            .collect();
        let mut wav = Vec::with_capacity(44 + data.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&16_000u32.to_le_bytes());
        wav.extend_from_slice(&32_000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        std::fs::write(base.with_extension("wav"), wav)?;
        std::fs::write(base.with_extension("txt"), log)?;
        println!(
            "Saved this session to {}",
            base.with_extension("wav").display()
        );
    }
    Ok(())
}
