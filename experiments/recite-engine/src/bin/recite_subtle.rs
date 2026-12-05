//! Subtle-mistake benchmark: a word recited as a near-identical word (one
//! sound different), spliced from the same reciter's own recordings.
//!   recite-subtle <model-dir> <ref-v2.json> <clips-dir> <reciter> [max-cases]
use recite_engine::{
    audio_file::load,
    listener::{Activity, Listener, Phoneme, Result},
    reference::Reference,
    tracker::{Event, Tracker},
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const FRAME: usize = 640;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Consonant,
    Vowel,
    Other,
}

struct Ayah {
    first: usize,
    segments: Vec<Vec<f32>>,
}

fn decode(listener: &mut Listener, audio: &[f32]) -> Result<Vec<Phoneme>> {
    listener.reset()?;
    let mut heard = Vec::new();
    for chunk in audio.chunks(1600) {
        heard.extend(listener.push(chunk)?);
    }
    heard.extend(listener.finish()?);
    Ok(heard)
}

/// The listener's output for a recording, chunk by chunk, so the tracker can
/// be replayed with different settings without running the model again.
struct Heard {
    chunks: Vec<(Vec<Phoneme>, usize, u32)>,
    activity: Vec<Activity>,
}

fn listen(listener: &mut Listener, audio: &[f32]) -> Result<Heard> {
    listener.reset()?;
    let mut chunks = Vec::new();
    for chunk in audio.chunks(1600) {
        let heard = listener.push(chunk)?;
        chunks.push((heard, listener.voiced().len(), listener.frames()));
    }
    let heard = listener.finish()?;
    chunks.push((heard, listener.voiced().len(), listener.frames() + 60));
    Ok(Heard {
        chunks,
        activity: listener.voiced().to_vec(),
    })
}

/// Run the tracker for words `[start, end)`; return flagged words.
fn flags(heard: &Heard, reference: &Reference, start: usize, end: usize) -> Vec<usize> {
    let mut tracker = Tracker::new(reference, start, end);
    let mut flagged: HashMap<usize, bool> = HashMap::new();
    for (phonemes, voiced, now) in &heard.chunks {
        for event in tracker.push(phonemes, &heard.activity[..*voiced], *now) {
            match event {
                Event::Word { word, status, .. } => {
                    flagged.insert(word, status.is_mistake());
                }
                Event::Withdrawn { word } => {
                    flagged.insert(word, false);
                }
                _ => {}
            }
        }
    }
    let mut out: Vec<usize> = flagged
        .into_iter()
        .filter(|(_, f)| *f)
        .map(|(w, _)| w)
        .collect();
    out.sort();
    out
}

/// (consonant, short vowel) evidence thresholds to compare.
const THRESHOLDS: [(f32, f32); 4] = [(6.0, 6.0), (4.0, 4.0), (3.0, 3.0), (2.0, 2.0)];

/// Classify how two phoneme strings differ, if by one edit (repeats collapsed).
fn one_edit(a: &[u8], b: &[u8], reference: &Reference) -> Option<Kind> {
    let collapse = |x: &[u8]| {
        let mut out: Vec<u8> = Vec::new();
        for &p in x {
            if out.last() != Some(&p) {
                out.push(p);
            }
        }
        out
    };
    let (a, b) = (collapse(a), collapse(b));
    if a == b || a.len().abs_diff(b.len()) > 1 {
        return None;
    }
    let kind = |p: u8| match reference.tokens[p as usize - 1] {
        'َ' | 'ُ' | 'ِ' => Kind::Vowel,
        'ا' | 'ۦ' | 'ۥ' | 'ں' | '۾' | 'ـ' | 'ڇ' | 'ٲ' | '\u{6dc}' | '\u{6ea}' | '\u{619}' => {
            Kind::Other
        }
        _ => Kind::Consonant,
    };
    if a.len() == b.len() {
        let diffs: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        if diffs.len() != 1 {
            return None;
        }
        let (x, y) = (kind(a[diffs[0]]), kind(b[diffs[0]]));
        return Some(if x == Kind::Consonant && y == Kind::Consonant {
            Kind::Consonant
        } else if x == Kind::Vowel && y == Kind::Vowel {
            Kind::Vowel
        } else {
            Kind::Other
        });
    }
    let (long, short) = if a.len() > b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    let i = (0..short.len())
        .find(|&i| long[i] != short[i])
        .unwrap_or(short.len());
    if long[i + 1..] != short[i..] {
        return None;
    }
    Some(match kind(long[i]) {
        Kind::Consonant => Kind::Consonant,
        Kind::Vowel => Kind::Vowel,
        Kind::Other => Kind::Other,
    })
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let model = PathBuf::from(&args[0]);
    let reference = Reference::open(Path::new(&args[1]))?;
    let clips = PathBuf::from(&args[2]);
    let reciter = &args[3];
    let max_cases: usize = args.get(4).map_or(Ok(160), |s| s.parse())?;
    let mut listener = Listener::open(&model.join("model.onnx"), &model.join("manifest.json"), 2)?;

    // Cut every ayah of Juz 30 into words.
    let mut ayahs: Vec<Ayah> = Vec::new();
    for &(surah, ayah, first, count) in &reference.ayahs {
        if surah < 78 {
            continue;
        }
        let path = clips.join(format!("{reciter}-{surah:03}{ayah:03}.mp3"));
        if !path.is_file() {
            continue;
        }
        let audio = load(&path)?;
        let heard = decode(&mut listener, &audio)?;
        let spans = Tracker::new(&reference, first, first + count).word_spans(&heard);
        if spans.len() != count {
            continue;
        }
        let mut segments = Vec::new();
        let mut cut = 0usize;
        for i in 0..count {
            let next = if i + 1 < count {
                ((spans[i].2 as usize + 1 + spans[i + 1].1 as usize) * FRAME / 2)
                    .clamp(cut, audio.len())
            } else {
                audio.len()
            };
            segments.push(audio[cut..next].to_vec());
            cut = next;
        }
        ayahs.push(Ayah { first, segments });
    }
    // Every cut word, by its phonemes.
    let mut words: Vec<(usize, usize, usize)> = Vec::new(); // (word, ayah index, segment index)
    for (a, ayah) in ayahs.iter().enumerate() {
        for i in 0..ayah.segments.len() {
            words.push((ayah.first + i, a, i));
        }
    }
    // Find replacements one sound away.
    let mut cases: Vec<(usize, usize, Kind)> = Vec::new(); // (target ayah idx, segment idx, replacement word idx in `words`)
    let mut seen = std::collections::HashSet::new();
    for (w, a, i) in &words {
        let target = &reference.words[*w];
        if target.connected.len() < 3 {
            continue;
        }
        for (k, (w2, _, _)) in words.iter().enumerate() {
            let other = &reference.words[*w2];
            if other.text == target.text {
                continue;
            }
            if let Some(kind) = one_edit(&target.connected, &other.connected, &reference)
                && seen.insert((target.text.clone(), other.text.clone()))
            {
                cases.push((*a * 1000 + *i, k, kind));
            }
        }
    }
    // Spread the cases over kinds, then cap.
    cases.sort_by_key(|c| (c.0 * 7919 + c.1 * 104729) % 1000003);
    cases.truncate(max_cases);
    let n = THRESHOLDS.len();
    let mut caught: Vec<HashMap<Kind, (usize, usize)>> = vec![HashMap::new(); n];
    let (mut extra, mut baseline_runs, mut baseline_flags) =
        (vec![0usize; n], 0usize, vec![0usize; n]);
    let mut baseline_done = std::collections::HashSet::new();
    let verbose = std::env::var_os("RECITE_VERBOSE").is_some();
    for (target, k, kind) in &cases {
        let (a, i) = (target / 1000, target % 1000);
        // A passage of up to three ayahs around the word.
        let from_ayah = a.saturating_sub(1);
        let to_ayah = (a + 1).min(ayahs.len() - 1);
        let start = ayahs[from_ayah].first;
        let end = ayahs[to_ayah].first + ayahs[to_ayah].segments.len();
        if end <= start || end - start > 80 {
            continue;
        }
        let (w2, a2, i2) = words[*k];
        let mut audio = Vec::new();
        for (b, ayah) in ayahs.iter().enumerate().take(to_ayah + 1).skip(from_ayah) {
            for (j, seg) in ayah.segments.iter().enumerate() {
                if b == a && j == i {
                    audio.extend_from_slice(&ayahs[a2].segments[i2]);
                } else {
                    audio.extend_from_slice(seg);
                }
            }
        }
        let word = ayahs[a].first + i;
        let heard = listen(&mut listener, &audio)?;
        let mut found = Vec::new();
        for (t, &(threshold, vowel)) in THRESHOLDS.iter().enumerate() {
            let limits = recite_engine::judge::Limits {
                letter: threshold,
                vowel,
                final_vowel: vowel,
                missing: f32::INFINITY,
                extra: f32::INFINITY,
            };
            recite_engine::judge::set_limits(limits);
            found = flags(&heard, &reference, start, end);
            let hit = found.contains(&word);
            let e = caught[t].entry(*kind).or_default();
            e.0 += hit as usize;
            e.1 += 1;
            extra[t] += found.iter().filter(|&&f| f != word).count();
        }
        let hit = found.contains(&word);
        if verbose {
            println!(
                "{:?} {} {}:{} said {} -> {}{}",
                kind,
                if hit { "CAUGHT" } else { "missed" },
                reference.words[word].surah,
                reference.words[word].ayah,
                reference.words[word].text,
                reference.words[w2].text,
                if found.iter().any(|&f| f != word) {
                    "  +extra"
                } else {
                    ""
                }
            );
        }
        // The same passage recited correctly: nothing should be flagged.
        if baseline_done.insert((start, end)) {
            let mut clean = Vec::new();
            for ayah in ayahs.iter().take(to_ayah + 1).skip(from_ayah) {
                for seg in &ayah.segments {
                    clean.extend_from_slice(seg);
                }
            }
            let heard = listen(&mut listener, &clean)?;
            baseline_runs += 1;
            let mut found = Vec::new();
            for (t, &(threshold, vowel)) in THRESHOLDS.iter().enumerate() {
                let limits = recite_engine::judge::Limits {
                    letter: threshold,
                    vowel,
                    final_vowel: vowel,
                    missing: f32::INFINITY,
                    extra: f32::INFINITY,
                };
                recite_engine::judge::set_limits(limits);
                found = flags(&heard, &reference, start, end);
                baseline_flags[t] += found.len();
            }
            if verbose && !found.is_empty() {
                println!(
                    "  FALSE on correct passage: {:?}",
                    found
                        .iter()
                        .map(|&f| &reference.words[f].text)
                        .collect::<Vec<_>>()
                );
            }
        }
    }
    for (t, threshold) in THRESHOLDS.iter().enumerate() {
        let mut kinds: Vec<_> = caught[t].iter().collect();
        kinds.sort_by_key(|k| format!("{:?}", k.0));
        print!(
            "SUBTLE {reciter} consonant {:>4} vowel {:>4}:",
            threshold.0, threshold.1
        );
        for (kind, (hit, total)) in kinds {
            print!("  {kind:?} {hit}/{total}");
        }
        println!(
            "  | extra {} | false on correct {} in {baseline_runs}",
            extra[t], baseline_flags[t]
        );
    }
    Ok(())
}
