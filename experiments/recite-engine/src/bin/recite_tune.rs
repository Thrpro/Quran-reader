//! Tuning set for the judging rules: run the listener once over many
//! recordings, store what it heard, then replay the tracker in seconds.
//!   recite-tune cache <model-dir> <ref> <clips-dir> <reciter|sessions:DIR> <out-dir> [max-cases]
//!   recite-tune eval  <ref> <out-dir> <split: tune|test|all> [consonant vowel final]...
use recite_engine::{
    audio_file::load,
    listener::{Activity, Listener, Phoneme, Result, VOCAB},
    reference::Reference,
    tracker::{Event, Tracker},
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const FRAME: usize = 640;

struct Heard {
    chunks: Vec<(Vec<Phoneme>, usize, u32)>,
    activity: Vec<Activity>,
}

/// One recording with what is known about it.
struct Item {
    /// swap | clean | noise | room | fast | slow | amateur
    group: String,
    reciter: String,
    start: usize,
    end: usize,
    /// The word recited wrongly, for swaps.
    target: usize,
    /// consonant/vowel/other and first/middle/last, for swaps.
    kind: String,
    heard: Heard,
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

fn save(path: &Path, item: &Item) -> Result<()> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    let head = format!(
        "{}\t{}\t{}\t{}\t{}\t{}\n",
        item.group, item.reciter, item.start, item.end, item.target, item.kind
    );
    out.write_all(&(head.len() as u32).to_le_bytes())?;
    out.write_all(head.as_bytes())?;
    out.write_all(&(item.heard.chunks.len() as u32).to_le_bytes())?;
    for (phonemes, voiced, now) in &item.heard.chunks {
        for v in [phonemes.len() as u32, *voiced as u32, *now] {
            out.write_all(&v.to_le_bytes())?;
        }
        for p in phonemes {
            out.write_all(&[p.id])?;
            out.write_all(&p.start.to_le_bytes())?;
            out.write_all(&p.end.to_le_bytes())?;
            out.write_all(&p.conf.to_le_bytes())?;
        }
    }
    out.write_all(&(item.heard.activity.len() as u32).to_le_bytes())?;
    for a in &item.heard.activity {
        out.write_all(&[a.voiced as u8])?;
        out.write_all(&a.doubt.to_le_bytes())?;
        for v in a.logp {
            // 1/100 nat is plenty.
            out.write_all(&((v.max(-300.0) * 100.0) as i16).to_le_bytes())?;
        }
    }
    Ok(())
}

fn read_item(path: &Path) -> Result<Item> {
    let mut data = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut data)?;
    let mut at = 0usize;
    let mut take = |n: usize| {
        at += n;
        &data[at - n..at]
    };
    let u32_of = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
    let f32_of = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
    let n = u32_of(take(4)) as usize;
    let head = String::from_utf8(take(n).to_vec())?;
    let f: Vec<&str> = head.trim_end().split('\t').collect();
    let count = u32_of(take(4));
    let mut chunks = Vec::new();
    for _ in 0..count {
        let (n, voiced, now) = (u32_of(take(4)), u32_of(take(4)), u32_of(take(4)));
        let mut phonemes = Vec::new();
        for _ in 0..n {
            let id = take(1)[0];
            let (start, end) = (u32_of(take(4)), u32_of(take(4)));
            let conf = f32_of(take(4));
            phonemes.push(Phoneme {
                id,
                start,
                end,
                conf,
            });
        }
        chunks.push((phonemes, voiced as usize, now));
    }
    let count = u32_of(take(4));
    let mut activity = Vec::new();
    for _ in 0..count {
        let voiced = take(1)[0] != 0;
        let doubt = f32_of(take(4));
        let mut logp = [0f32; VOCAB];
        for v in &mut logp {
            *v = i16::from_le_bytes(take(2).try_into().unwrap()) as f32 / 100.0;
        }
        activity.push(Activity {
            voiced,
            doubt,
            logp,
        });
    }
    Ok(Item {
        group: f[0].into(),
        reciter: f[1].into(),
        start: f[2].parse()?,
        end: f[3].parse()?,
        target: f[4].parse()?,
        kind: f.get(5).copied().unwrap_or("").into(),
        heard: Heard { chunks, activity },
    })
}

fn collapse(x: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for &p in x {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

/// How two words differ, if by exactly one sound: "kind place".
fn one_edit(a: &[u8], b: &[u8], reference: &Reference) -> Option<String> {
    let (a, b) = (collapse(a), collapse(b));
    if a == b || a.len().abs_diff(b.len()) > 1 {
        return None;
    }
    let kind = |p: u8| match reference.tokens[p as usize - 1] {
        'َ' | 'ُ' | 'ِ' => "vowel",
        'ا' | 'ۦ' | 'ۥ' | 'ں' | '۾' | 'ـ' | 'ڇ' | 'ٲ' | '\u{6dc}' | '\u{6ea}' | '\u{619}' => {
            "other"
        }
        _ => "consonant",
    };
    let (at, kind) = if a.len() == b.len() {
        let d: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        if d.len() != 1 {
            return None;
        }
        let (x, y) = (kind(a[d[0]]), kind(b[d[0]]));
        (d[0], if x == y && x != "other" { x } else { "other" })
    } else {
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
        let k = match kind(long[i]) {
            "consonant" => "added/dropped-consonant",
            "vowel" => "added/dropped-vowel",
            _ => "other",
        };
        (i, k)
    };
    let place = if at == 0 {
        "first"
    } else if at + 1 >= a.len() {
        "last"
    } else {
        "middle"
    };
    Some(format!("{kind} {place}"))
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

fn warp(audio: &[f32], speed: f32) -> Vec<f32> {
    (0..(audio.len() as f32 / speed) as usize)
        .map(|i| {
            let x = i as f32 * speed;
            let (a, f) = (x as usize, x.fract());
            audio.get(a).copied().unwrap_or(0.0) * (1.0 - f)
                + audio.get(a + 1).copied().unwrap_or(0.0) * f
        })
        .collect()
}

fn room(audio: &[f32]) -> Vec<f32> {
    let mut out = audio.to_vec();
    for (delay, gain) in [
        (480usize, 0.5f32),
        (1100, 0.4),
        (1900, 0.3),
        (3100, 0.22),
        (4700, 0.15),
    ] {
        for i in delay..audio.len() {
            out[i] += audio[i - delay] * gain;
        }
    }
    let (mut low, mut dc, mut last) = (0.0f32, 0.0f32, 0.0f32);
    for x in &mut out {
        low += 0.7 * (*x - low);
        dc = 0.92 * (dc + low - last);
        last = low;
        *x = (dc * 1.6).clamp(-0.6, 0.6);
    }
    out
}

struct Ayah {
    first: usize,
    segments: Vec<Vec<f32>>,
}

fn cache(args: &[String]) -> Result<()> {
    let model = PathBuf::from(&args[0]);
    let reference = Reference::open(Path::new(&args[1]))?;
    let clips = PathBuf::from(&args[2]);
    let source = &args[3];
    let out = PathBuf::from(&args[4]);
    let max_cases: usize = args.get(5).map_or(Ok(250), |s| s.parse())?;
    std::fs::create_dir_all(&out)?;
    let mut listener = Listener::open(&model.join("model.onnx"), &model.join("manifest.json"), 2)?;
    let mut count = 0usize;
    let mut store =
        |group: &str, reciter: &str, start, end, target, kind: &str, heard: Heard| -> Result<()> {
            let item = Item {
                group: group.into(),
                reciter: reciter.into(),
                start,
                end,
                target,
                kind: kind.into(),
                heard,
            };
            count += 1;
            save(
                &out.join(format!("{reciter}-{group}-{count:04}.bin")),
                &item,
            )
        };
    if let Some(dir) = source.strip_prefix("sessions:") {
        let tag = Path::new(dir)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("sessions")
            .to_string();
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|e| Some(e.ok()?.path()))
            .collect();
        files.retain(|f| f.extension().is_some_and(|e| e == "wav"));
        files.sort();
        for file in files {
            let text = std::fs::read_to_string(file.with_extension("txt"))?;
            let ayahs = text
                .lines()
                .find_map(|l| l.strip_prefix("ayahs "))
                .ok_or("no ayahs line")?;
            let range = ayahs.split(',').next().unwrap();
            let (from, to) = range.split_once('-').ok_or("bad range")?;
            let parse = |s: &str| -> Result<(u32, u32)> {
                let (a, b) = s.trim().split_once(':').ok_or("bad ayah")?;
                Ok((a.parse()?, b.parse()?))
            };
            let from = parse(from)?;
            let to = if to.contains(':') {
                parse(to)?
            } else {
                (from.0, to.trim().parse()?)
            };
            let start = reference.ayah_start(from.0, from.1).ok_or("ayah")?;
            let end = reference
                .ayahs
                .iter()
                .find(|a| (a.0, a.1) == to)
                .map(|a| a.2 + a.3)
                .ok_or("ayah")?;
            let heard = listen(&mut listener, &load(&file)?)?;
            store("amateur", &tag, start, end, usize::MAX, "", heard)?;
        }
        return Ok(());
    }
    let reciter = source.as_str();
    // Whole passages outside Juz 30, for reciters with only a few clips.
    for (surah, first, last) in [(1u32, 1u32, 7u32), (93, 1, 11), (67, 1, 12), (36, 1, 12)] {
        let mut audio = Vec::new();
        for ayah in first..=last {
            let path = clips.join(format!("{reciter}-{surah:03}{ayah:03}.mp3"));
            if path.is_file() {
                audio.extend(load(&path)?);
            }
        }
        let start = reference.ayah_start(surah, first).unwrap();
        let end = reference
            .ayahs
            .iter()
            .find(|a| (a.0, a.1) == (surah, last))
            .map(|a| a.2 + a.3)
            .unwrap();
        for (group, audio) in [
            ("clean", audio.clone()),
            ("noise", noisy(&audio, 15.0)),
            ("room", room(&audio)),
            ("fast", warp(&audio, 1.2)),
            ("slow", warp(&audio, 0.87)),
        ] {
            let heard = listen(&mut listener, &audio)?;
            store(group, reciter, start, end, usize::MAX, "", heard)?;
        }
    }
    // Juz 30 swaps, where the reciter has it.
    let mut ayahs: Vec<Ayah> = Vec::new();
    for &(surah, ayah, first, n) in &reference.ayahs {
        let path = clips.join(format!("{reciter}-{surah:03}{ayah:03}.mp3"));
        if surah < 78 || !path.is_file() {
            continue;
        }
        let audio = load(&path)?;
        let heard = listen(&mut listener, &audio)?;
        let all: Vec<Phoneme> = heard.chunks.into_iter().flat_map(|c| c.0).collect();
        let spans = Tracker::new(&reference, first, first + n).word_spans(&all);
        if spans.len() != n {
            continue;
        }
        let mut segments = Vec::new();
        let mut cut = 0usize;
        for i in 0..n {
            let next = if i + 1 < n {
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
    if ayahs.len() < 300 {
        return Ok(());
    }
    let words: Vec<(usize, usize, usize)> = ayahs
        .iter()
        .enumerate()
        .flat_map(|(a, x)| (0..x.segments.len()).map(move |i| (x.first + i, a, i)))
        .collect();
    let mut cases = Vec::new();
    let mut seen = HashSet::new();
    for &(w, a, i) in &words {
        let target = &reference.words[w];
        if target.connected.len() < 3 {
            continue;
        }
        for &(w2, a2, i2) in &words {
            let other = &reference.words[w2];
            // Both words must be in the middle of an ayah or both at its end,
            // so that joined and paused forms match.
            let same_place = (i + 1 == ayahs[a].segments.len())
                == (i2 + 1 == ayahs[a2].segments.len())
                && (i == 0) == (i2 == 0);
            if other.text != target.text
                && same_place
                && let Some(kind) = one_edit(&target.connected, &other.connected, &reference)
                && seen.insert((target.text.clone(), other.text.clone()))
            {
                cases.push((a, i, a2, i2, kind));
            }
        }
    }
    cases.sort_by_key(|c| (c.0 * 7919 + c.1 * 104729 + c.2 * 31) % 1000003);
    cases.truncate(max_cases);
    let mut done = HashSet::new();
    for (a, i, a2, i2, kind) in &cases {
        let from = a.saturating_sub(1);
        let to = (a + 1).min(ayahs.len() - 1);
        let start = ayahs[from].first;
        let end = ayahs[to].first + ayahs[to].segments.len();
        if end <= start || end - start > 80 {
            continue;
        }
        let build = |swap: bool| {
            let mut audio = Vec::new();
            for (b, ayah) in ayahs.iter().enumerate().take(to + 1).skip(from) {
                for (j, seg) in ayah.segments.iter().enumerate() {
                    if swap && b == *a && j == *i {
                        audio.extend_from_slice(&ayahs[*a2].segments[*i2]);
                    } else {
                        audio.extend_from_slice(seg);
                    }
                }
            }
            audio
        };
        let heard = listen(&mut listener, &build(true))?;
        store(
            "swap",
            reciter,
            start,
            end,
            ayahs[*a].first + i,
            kind,
            heard,
        )?;
        if done.insert((start, end)) {
            let clean = build(false);
            let heard = listen(&mut listener, &clean)?;
            store("clean", reciter, start, end, usize::MAX, "juz30", heard)?;
        }
    }
    Ok(())
}

/// Reciters used to choose the limits; the others only to check them.
fn tuning(reciter: &str) -> bool {
    if reciter.starts_with("sessions") {
        // Alternate sessions, so no voice is in both halves (the room copies
        // of a session go with it).
        let number: u32 = reciter
            .trim_end_matches(".bin")
            .rsplit('-')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        return number.is_multiple_of(2);
    }
    ["Alafasy", "Maher", "Ghamadi", "Abdurrahmaan"]
        .iter()
        .any(|r| reciter.starts_with(r))
}

fn eval(args: &[String]) -> Result<()> {
    let reference = Reference::open(Path::new(&args[0]))?;
    let split = args[2].as_str();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&args[1])?
        .filter_map(|e| Some(e.ok()?.path()))
        .collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "bin"));
    files.sort();
    let wanted = |f: &PathBuf| {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        split == "all" || tuning(&name) == (split == "tune")
    };
    files.retain(wanted);
    let items: Vec<Item> = files.iter().map(|f| read_item(f)).collect::<Result<_>>()?;
    let mut limits: Vec<[f32; 3]> = args[3..]
        .chunks(3)
        .filter(|c| c.len() == 3)
        .map(|c| Ok([c[0].parse()?, c[1].parse()?, c[2].parse()?]))
        .collect::<Result<_>>()?;
    if limits.is_empty() {
        limits.push([f32::NAN; 3]);
    }
    let verbose = std::env::var_os("RECITE_VERBOSE").is_some();
    for limit in limits {
        if !limit[0].is_nan() {
            let missing = std::env::var("MISSING")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(f32::INFINITY);
            let extra = std::env::var("EXTRA")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(f32::INFINITY);
            recite_engine::judge::set_limits(recite_engine::judge::Limits {
                letter: limit[0],
                vowel: limit[1],
                final_vowel: limit[2],
                missing,
                extra,
            });
        }
        let mut swaps: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut fine: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
        let mut extra = 0;
        for item in &items {
            let mut flagged: HashMap<usize, bool> = HashMap::new();
            let mut detail: HashMap<usize, String> = HashMap::new();
            let mut tracker = Tracker::new(&reference, item.start, item.end);
            let mut lost = 0;
            for (phonemes, voiced, now) in &item.heard.chunks {
                for event in tracker.push(phonemes, &item.heard.activity[..*voiced], *now) {
                    match &event {
                        Event::Word { word, status, .. } => {
                            flagged.insert(*word, status.is_mistake());
                            detail.insert(*word, event.describe(&reference));
                        }
                        Event::Withdrawn { word } => {
                            flagged.insert(*word, false);
                        }
                        Event::Lost { .. } => lost += 1,
                        _ => {}
                    }
                }
            }
            let bad: Vec<usize> = flagged
                .iter()
                .filter(|(_, f)| **f)
                .map(|(w, _)| *w)
                .collect();
            if item.group == "swap" {
                let hit = bad.contains(&item.target);
                for key in [
                    item.kind.clone(),
                    item.kind.split(' ').next().unwrap().to_string() + " ALL",
                ] {
                    let e = swaps.entry(key).or_default();
                    e.0 += hit as usize;
                    e.1 += 1;
                }
                if verbose && !hit {
                    eprintln!(
                        "  MISSED [{}] {} :: {}",
                        item.kind,
                        detail
                            .get(&item.target)
                            .map_or("(not judged)", |d| d.as_str()),
                        bad.iter()
                            .filter(|w| w.abs_diff(item.target) <= 1)
                            .map(|w| detail[w].clone())
                            .collect::<Vec<_>>()
                            .join(" | ")
                    );
                }
                extra += bad.iter().filter(|&&w| w != item.target).count();
            } else {
                let e = fine.entry(item.group.clone()).or_default();
                e.0 += bad.len();
                e.1 += item.end - item.start;
                e.2 += lost;
                if verbose {
                    for w in &bad {
                        println!("  FALSE [{} {}] {}", item.group, item.reciter, detail[w]);
                    }
                }
            }
        }
        println!("limits {limit:?}  ({split})");
        for (k, (hit, n)) in &swaps {
            println!(
                "   {k:32} {hit:4}/{n:<4} {:3.0}%",
                *hit as f32 * 100.0 / *n as f32
            );
        }
        println!("   other words flagged in swap passages: {extra}");
        for (k, (bad, words, lost)) in &fine {
            println!(
                "   correct, {k:8} {bad:3} false flags in {words} words ({:.2} per 1000), lost {lost}x",
                *bad as f32 * 1000.0 / *words as f32
            );
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("cache") => cache(&args[1..]),
        Some("eval") => eval(&args[1..]),
        _ => Err("usage: recite-tune cache|eval ...".into()),
    }
}
