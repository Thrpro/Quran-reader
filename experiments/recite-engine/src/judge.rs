//! Judging a word sound by sound: was one letter or vowel of it replaced,
//! left out or added?
//!
//! Two things must agree before a sound counts as changed:
//!
//! 1. the listener's own transcript of the word shows the change, and
//! 2. its full probabilities explain the audio clearly better with the change
//!    than with any accepted pronunciation of the word. The sounds heard just
//!    before and after the word are part of both readings, so the word's first
//!    letter and last vowel are compared in their real surroundings.
use crate::listener::{Activity, Phoneme};
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Consonant,
    Vowel,
    Long,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A letter heard as another letter.
    Letter,
    /// A short vowel inside the word heard as another short vowel.
    Vowel,
    /// The word's last short vowel heard as another one.
    FinalVowel,
    /// A letter that was not heard.
    Missing,
    /// A letter that does not belong to the word.
    Extra,
}

/// One changed sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slip {
    pub kind: Kind,
    /// Position in the expected pronunciation (repeats collapsed).
    pub at: usize,
    /// The sound expected there (0 for an extra one).
    pub expected: u8,
    /// The sound heard instead (0 for a missing one).
    pub heard: u8,
    /// How much better the change explains the audio, in nats.
    pub evidence: f32,
}

/// How much evidence (nats) each kind of change needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub letter: f32,
    pub vowel: f32,
    pub final_vowel: f32,
    pub missing: f32,
    pub extra: f32,
}

pub const NORMAL: Limits = Limits {
    letter: 3.5,
    vowel: 3.0,
    final_vowel: 3.0,
    missing: f32::INFINITY,
    extra: f32::INFINITY,
};
pub const STRICT: Limits = Limits {
    letter: 2.0,
    vowel: 1.5,
    final_vowel: 1.5,
    missing: f32::INFINITY,
    extra: f32::INFINITY,
};

static LIMITS: [AtomicU32; 5] = [const { AtomicU32::new(u32::MAX) }; 5];

pub fn limits() -> Limits {
    let get = |i: usize, default: f32| match LIMITS[i].load(Ordering::Relaxed) {
        u32::MAX => default,
        bits => f32::from_bits(bits),
    };
    Limits {
        letter: get(0, NORMAL.letter),
        vowel: get(1, NORMAL.vowel),
        final_vowel: get(2, NORMAL.final_vowel),
        missing: get(3, NORMAL.missing),
        extra: get(4, NORMAL.extra),
    }
}

pub fn set_limits(l: Limits) {
    for (slot, value) in LIMITS
        .iter()
        .zip([l.letter, l.vowel, l.final_vowel, l.missing, l.extra])
    {
        slot.store(value.to_bits(), Ordering::Relaxed);
    }
}

/// Repeats collapsed: lengthening and doubling may come out as one token.
pub fn collapse(ids: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(ids.len());
    for &p in ids {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

/// Best CTC path score of `labels` (no equal neighbours) over `frames`.
fn ctc_best(labels: &[u8], frames: &[Activity]) -> f32 {
    if labels.is_empty() || frames.len() < labels.len() {
        return f32::NEG_INFINITY;
    }
    let n = labels.len() * 2 + 1;
    let ext = |s: usize| {
        if s.is_multiple_of(2) {
            0
        } else {
            labels[s / 2] as usize
        }
    };
    let mut alpha = vec![f32::NEG_INFINITY; n];
    alpha[0] = frames[0].logp[0];
    alpha[1] = frames[0].logp[labels[0] as usize];
    let mut next = vec![f32::NEG_INFINITY; n];
    for frame in &frames[1..] {
        for s in 0..n {
            let mut best = alpha[s];
            if s >= 1 {
                best = best.max(alpha[s - 1]);
            }
            if s >= 2 && s % 2 == 1 {
                best = best.max(alpha[s - 2]);
            }
            next[s] = best + frame.logp[ext(s)];
        }
        std::mem::swap(&mut alpha, &mut next);
    }
    alpha[n - 1].max(alpha[n - 2])
}

/// Edit operations turning `expected` into `heard`, as index pairs.
fn edits(
    expected: &[u8],
    heard: &[u8],
    sound: &dyn Fn(u8) -> Sound,
) -> Vec<(Option<usize>, Option<usize>)> {
    let (n, m) = (expected.len(), heard.len());
    let width = m + 1;
    let sub = |i: usize, j: usize| {
        if expected[i] == heard[j] {
            0.0
        } else if sound(expected[i]) == sound(heard[j]) {
            1.0
        } else {
            1.7
        }
    };
    let mut d = vec![0f32; (n + 1) * width];
    for i in 0..=n {
        for j in 0..=m {
            d[i * width + j] = if i == 0 {
                j as f32
            } else if j == 0 {
                i as f32
            } else {
                (d[(i - 1) * width + j - 1] + sub(i - 1, j - 1))
                    .min(d[(i - 1) * width + j] + 1.0)
                    .min(d[i * width + j - 1] + 1.0)
            };
        }
    }
    let (mut i, mut j) = (n, m);
    let mut out = Vec::new();
    while i > 0 || j > 0 {
        let here = d[i * width + j];
        if i > 0 && j > 0 && (d[(i - 1) * width + j - 1] + sub(i - 1, j - 1) - here).abs() < 1e-4 {
            if expected[i - 1] != heard[j - 1] {
                out.push((Some(i - 1), Some(j - 1)));
            }
            i -= 1;
            j -= 1;
        } else if i > 0 && (d[(i - 1) * width + j] + 1.0 - here).abs() < 1e-4 {
            out.push((Some(i - 1), None));
            i -= 1;
        } else {
            out.push((Some(i), Some(j - 1)));
            let last = out.len() - 1;
            // An addition before expected sound `i`: marked by a position
            // that is paired with a sound yet not consumed.
            out[last].0 = None;
            j -= 1;
        }
    }
    out.reverse();
    out
}

/// What surrounds and fills the word being judged.
pub struct Context<'a> {
    /// Accepted pronunciations; the first is the one joined to the next word.
    pub variants: &'a [Vec<u8>],
    /// Sounds heard just before and just after the word.
    pub before: &'a [Phoneme],
    pub heard: &'a [Phoneme],
    pub after: &'a [Phoneme],
    pub voiced: &'a [Activity],
    pub hamza: u8,
    pub noon: u8,
    /// The last word of an ayah: the reference only has its stopping form,
    /// where a ta marbuta is `stopped_ta` (ه), but joined it is `ta` (ت).
    pub ayah_end: bool,
    pub stopped_ta: u8,
    pub ta: u8,
    pub sound: &'a dyn Fn(u8) -> Sound,
}

/// Frames of silence between the word and a neighbour that make them separate.
const BREAK: u32 = 12;
/// A transcript sound this uncertain is no evidence of a change.
const CONFIDENT: f32 = 0.5;

/// Every sound of the word that the transcript shows changed, with the
/// evidence for it (which may be negative). Compare with [`limits`].
pub fn changes(c: &Context) -> Vec<Slip> {
    let (Some(first), Some(last)) = (c.heard.first(), c.heard.last()) else {
        return Vec::new();
    };
    let joined_before: Vec<Phoneme> = match c.before.last() {
        Some(p) if first.start.saturating_sub(p.end) <= BREAK => c.before.to_vec(),
        _ => Vec::new(),
    };
    let joined_after: Vec<Phoneme> = match c.after.first() {
        Some(p) if p.start.saturating_sub(last.end) <= BREAK => c.after.to_vec(),
        _ => Vec::new(),
    };
    let from = joined_before
        .first()
        .map_or(first.start.saturating_sub(3), |p| p.start) as usize;
    let to = joined_after.last().map_or(last.end + 3, |p| p.end) as usize;
    let to = to.min(c.voiced.len().saturating_sub(1));
    if from > to {
        return Vec::new();
    }
    let frames = &c.voiced[from..=to];
    let left: Vec<u8> = collapse(&joined_before.iter().map(|p| p.id).collect::<Vec<_>>());
    let right: Vec<u8> = collapse(&joined_after.iter().map(|p| p.id).collect::<Vec<_>>());
    let whole = |word: &[u8]| {
        let mut all = left.clone();
        all.extend_from_slice(word);
        all.extend_from_slice(&right);
        collapse(&all)
    };
    // Transcript of the word, repeats collapsed, keeping the best confidence.
    let mut heard: Vec<(u8, f32)> = Vec::new();
    for p in c.heard {
        match heard.last_mut() {
            Some(h) if h.0 == p.id => h.1 = h.1.max(p.conf),
            _ => heard.push((p.id, p.conf)),
        }
    }
    let heard_ids: Vec<u8> = heard.iter().map(|h| h.0).collect();

    // Accepted pronunciations, also without a word-initial hamza (silent when
    // joined) with or without its vowel.
    let mut accepted: Vec<Vec<u8>> = Vec::new();
    for v in c.variants.iter().filter(|v| !v.is_empty()) {
        let v = collapse(v);
        if v[0] == c.hamza && v.len() > 3 {
            accepted.push(v[1..].to_vec());
            accepted.push(v[2..].to_vec());
        }
        // Stopping part way through the ending (a ta marbuta said as t, a
        // tanween or last vowel left off) is still this word.
        let mut cut = v.clone();
        while cut.len() > 2 && (c.sound)(cut[cut.len() - 1]) == Sound::Vowel
            || cut.len() > 3 && cut[cut.len() - 1] == c.noon
        {
            cut.pop();
            accepted.push(cut.clone());
        }
        accepted.push(v);
    }
    // Is the word's first hamza only there when starting on it?
    let joining = c
        .variants
        .first()
        .is_some_and(|v| v.first() != Some(&c.hamza));
    let base = accepted
        .iter()
        .map(|v| ctc_best(&whole(v), frames))
        .fold(f32::NEG_INFINITY, f32::max);
    if !base.is_finite() {
        return Vec::new();
    }
    let mut found: Vec<Slip> = Vec::new();
    for (index, v) in c.variants.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
        let v = collapse(v);
        let ops = edits(&v, &heard_ids, c.sound);
        // A word that differs in many places is not a slip of one sound.
        if ops.len() > 1 + v.len() / 4 {
            continue;
        }
        for (position, &(e, h)) in ops.iter().enumerate() {
            let slip = match (e, h) {
                (Some(i), Some(j)) => {
                    let (want, got) = (v[i], heard[j].0);
                    let (a, b) = ((c.sound)(want), (c.sound)(got));
                    if a != b || heard[j].1 < CONFIDENT || (i == 0 && want == c.hamza) {
                        continue;
                    }
                    // The vowel of a joining hamza, or what is left of it, may
                    // belong to the word before.
                    if joining && v[0] == c.hamza && i <= 1 {
                        continue;
                    }
                    if c.ayah_end && i + 1 == v.len() && (want, got) == (c.stopped_ta, c.ta) {
                        continue;
                    }
                    let kind = match a {
                        Sound::Consonant => Kind::Letter,
                        Sound::Vowel if i + 1 < v.len() => Kind::Vowel,
                        // The last vowel is dropped when stopping, so it is
                        // only judged when joined to the next word.
                        Sound::Vowel if index == 0 && !joined_after.is_empty() => Kind::FinalVowel,
                        _ => continue,
                    };
                    let mut trial = v.clone();
                    trial[i] = got;
                    if (i > 0 && v[i - 1] == got) || v.get(i + 1) == Some(&got) {
                        continue;
                    }
                    Slip {
                        kind,
                        at: i,
                        expected: want,
                        heard: got,
                        evidence: ctc_best(&whole(&trial), frames) - base,
                    }
                }
                (Some(i), None) => {
                    if (c.sound)(v[i]) != Sound::Consonant || (i == 0 && v[i] == c.hamza) {
                        continue;
                    }
                    let mut trial = v.clone();
                    trial.remove(i);
                    let trial = collapse(&trial);
                    Slip {
                        kind: Kind::Missing,
                        at: i,
                        expected: v[i],
                        heard: 0,
                        evidence: ctc_best(&whole(&trial), frames) - base,
                    }
                }
                (None, Some(j)) => {
                    let got = heard[j].0;
                    if (c.sound)(got) != Sound::Consonant
                        || got == c.hamza
                        || heard[j].1 < CONFIDENT
                    {
                        continue;
                    }
                    // Where in the word: after the expected sounds so far.
                    let dropped = ops[..position].iter().filter(|o| o.1.is_none()).count();
                    let added = ops[..position].iter().filter(|o| o.0.is_none()).count();
                    let at = (j + dropped - added.min(j + dropped)).min(v.len());
                    let mut trial = v.clone();
                    trial.insert(at, got);
                    let trial = collapse(&trial);
                    Slip {
                        kind: Kind::Extra,
                        at,
                        expected: 0,
                        heard: got,
                        evidence: ctc_best(&whole(&trial), frames) - base,
                    }
                }
                (None, None) => continue,
            };
            match found
                .iter_mut()
                .find(|s| (s.expected, s.heard) == (slip.expected, slip.heard))
            {
                Some(s) if s.evidence < slip.evidence => *s = slip,
                Some(_) => {}
                None => found.push(slip),
            }
        }
    }
    found
}

/// The changes with enough evidence to call a mistake.
pub fn slips(c: &Context, limits: Limits) -> Vec<Slip> {
    let mut found = changes(c);
    // The very first sound after a pause is the one the listener is least
    // sure of, so it takes twice the evidence.
    let after_pause = match (c.before.last(), c.heard.first()) {
        (Some(b), Some(h)) => h.start.saturating_sub(b.end) > BREAK,
        _ => true,
    };
    found.retain(|s| {
        s.evidence
            >= match s.kind {
                Kind::Letter if s.at == 0 && after_pause => limits.letter * 2.0,
                Kind::Letter => limits.letter,
                Kind::Vowel => limits.vowel,
                Kind::FinalVowel => limits.final_vowel,
                Kind::Missing => limits.missing,
                Kind::Extra => limits.extra,
            }
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listener::VOCAB;

    fn sound(p: u8) -> Sound {
        if p < 20 {
            Sound::Consonant
        } else {
            Sound::Vowel
        }
    }

    /// Three clear frames per sound with a blank between sounds.
    fn say(ids: &[u8]) -> (Vec<Phoneme>, Vec<Activity>) {
        let mut phonemes = Vec::new();
        let mut frames = Vec::new();
        let frame = |id: usize| {
            let mut a = Activity {
                logp: [-9.0; VOCAB],
                ..Activity::default()
            };
            a.logp[id] = -0.05;
            a
        };
        for &id in ids {
            let start = frames.len() as u32;
            frames.extend([frame(id as usize), frame(id as usize)]);
            phonemes.push(Phoneme {
                id,
                start,
                end: start + 1,
                conf: 0.95,
            });
            frames.push(frame(0));
        }
        (phonemes, frames)
    }

    fn judge(expected: &[&[u8]], spoken: &[u8], word: std::ops::Range<usize>) -> Vec<Slip> {
        let (p, voiced) = say(spoken);
        let variants: Vec<Vec<u8>> = expected.iter().map(|v| v.to_vec()).collect();
        slips(
            &Context {
                variants: &variants,
                before: &p[..word.start],
                heard: &p[word.clone()],
                after: &p[word.end..],
                voiced: &voiced,
                hamza: 1,
                noon: 19,
                ayah_end: false,
                stopped_ta: 18,
                ta: 17,
                sound: &sound,
            },
            NORMAL,
        )
    }

    #[test]
    fn a_correct_word_has_no_slips() {
        assert!(
            judge(
                &[&[5, 30, 6, 31, 7, 30]],
                &[9, 30, 5, 30, 6, 31, 7, 30, 8, 31],
                2..8
            )
            .is_empty()
        );
    }

    #[test]
    fn first_letter_inner_vowel_and_final_vowel_are_judged() {
        let word: &[u8] = &[5, 30, 6, 31, 7, 30];
        let first = judge(&[word], &[9, 30, 4, 30, 6, 31, 7, 30, 8, 31], 2..8);
        assert_eq!(
            (first[0].kind, first[0].expected, first[0].heard),
            (Kind::Letter, 5, 4)
        );
        let inner = judge(&[word], &[9, 30, 5, 32, 6, 31, 7, 30, 8, 31], 2..8);
        assert_eq!(inner[0].kind, Kind::Vowel);
        let last = judge(&[word], &[9, 30, 5, 30, 6, 31, 7, 32, 8, 31], 2..8);
        assert_eq!(
            (last[0].kind, last[0].expected, last[0].heard),
            (Kind::FinalVowel, 30, 32)
        );
    }

    #[test]
    fn stopping_on_a_word_is_not_a_slip() {
        // Paused form accepted, final vowel dropped.
        assert!(
            judge(
                &[&[5, 30, 6, 31, 7, 30], &[5, 30, 6, 31, 7]],
                &[9, 30, 5, 30, 6, 31, 7],
                2..7
            )
            .is_empty()
        );
    }
}
