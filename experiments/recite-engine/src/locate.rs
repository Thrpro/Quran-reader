//! Finds where in the Quran a stretch of recitation comes from.
//!
//! Matching uses a "skeleton" of the phonemes: consonants and long vowels,
//! with repeats collapsed. Short vowels, lengthening and nasalisation are the
//! least reliable things the listener hears and the least useful for telling
//! passages apart, so they are left out. Candidate places come from shared
//! three-sound sequences (votes along each alignment diagonal) and are then
//! checked with an edit distance.
use crate::reference::Reference;
use std::collections::HashMap;

/// A place, as the reference word where the heard stretch begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Located {
    /// The recitation clearly matches here.
    Found { word: usize, heard_from: usize },
    /// It matches several places equally well (a repeated phrase): keep listening.
    Ambiguous,
    /// Not enough heard, or nothing matches well enough yet.
    NotYet,
}

pub struct Locator {
    /// Skeleton of the whole Quran in order.
    skeleton: Vec<u8>,
    /// Reference word for each skeleton position.
    word_of: Vec<u32>,
    /// Positions of each three-sound sequence.
    grams: HashMap<u32, Vec<u32>>,
    /// Skeletons of phrases recited before a passage that are not part of it.
    openings: Vec<Vec<u8>>,
    keep: [bool; 64],
}

const MIN_SKELETON: usize = 9;
const MAX_FIT: f32 = 0.34;
const MIN_LEAD: f32 = 0.12;
/// Very common sequences say little about the place; skip them.
const MAX_GRAM_HITS: usize = 2500;

fn gram(a: u8, b: u8, c: u8) -> u32 {
    (a as u32) << 16 | (b as u32) << 8 | c as u32
}

/// Edit distance of `needle` against the best-matching substring of `hay`,
/// and where in `hay` that substring starts.
fn substring_distance(needle: &[u8], hay: &[u8]) -> (usize, usize) {
    let m = hay.len();
    let mut prev: Vec<(usize, usize)> = (0..=m).map(|j| (0, j)).collect();
    let mut cur = vec![(0usize, 0usize); m + 1];
    for (i, &n) in needle.iter().enumerate() {
        cur[0] = (i + 1, 0);
        for j in 1..=m {
            let sub = (prev[j - 1].0 + usize::from(hay[j - 1] != n), prev[j - 1].1);
            let del = (prev[j].0 + 1, prev[j].1);
            let ins = (cur[j - 1].0 + 1, cur[j - 1].1);
            cur[j] = sub.min(del).min(ins);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev.iter()
        .skip(1)
        .min_by_key(|(d, _)| *d)
        .map_or((needle.len(), 0), |&(d, start)| (d, start))
}

impl Locator {
    pub fn new(reference: &Reference) -> Self {
        let mut keep = [false; 64];
        for (i, &c) in reference.tokens.iter().enumerate() {
            keep[i + 1] = !matches!(
                c,
                'َ' | 'ُ' | 'ِ' | '\u{6ea}' | '\u{619}' | 'ں' | '۾' | 'ـ' | 'ڇ' | '\u{6dc}' | 'ٲ'
            );
        }
        let mut locator = Self {
            skeleton: Vec::with_capacity(400_000),
            word_of: Vec::with_capacity(400_000),
            grams: HashMap::new(),
            openings: Vec::new(),
            keep,
        };
        for (index, word) in reference.words.iter().enumerate() {
            for &p in &word.connected {
                if locator.keep[p as usize & 63] && locator.skeleton.last() != Some(&p) {
                    locator.skeleton.push(p);
                    locator.word_of.push(index as u32);
                }
            }
        }
        for i in 2..locator.skeleton.len() {
            let s = &locator.skeleton;
            locator
                .grams
                .entry(gram(s[i - 2], s[i - 1], s[i]))
                .or_default()
                .push(i as u32 - 2);
        }
        let basmala: Vec<u8> = reference.words[..4]
            .iter()
            .flat_map(|w| w.connected.iter().copied())
            .collect();
        let istiadha = reference.encode("ءَعُۥۥذُبِللَااهِمِنَششَيطَاانِررَجِۦۦم");
        locator.openings = vec![
            locator.skeletonize(&istiadha).0,
            locator.skeletonize(&basmala).0,
        ];
        locator
    }

    /// Skeleton of heard phonemes, with the index of each kept phoneme.
    fn skeletonize(&self, phonemes: &[u8]) -> (Vec<u8>, Vec<usize>) {
        let mut out = Vec::new();
        let mut at = Vec::new();
        for (i, &p) in phonemes.iter().enumerate() {
            if self.keep[p as usize & 63] && out.last() != Some(&p) {
                out.push(p);
                at.push(i);
            }
        }
        (out, at)
    }

    /// Where `heard` (phoneme ids, oldest first) was recited from. `near` is a
    /// word the reciter is probably close to (the page on screen); among equal
    /// matches the nearest wins, and a match there needs less margin.
    pub fn locate(&self, heard: &[u8], near: Option<usize>) -> Located {
        let (mut skeleton, mut at) = self.skeletonize(heard);
        // Leave out a leading isti'adha and basmala: they belong to no passage.
        loop {
            let mut stripped = false;
            for opening in &self.openings {
                if skeleton.len() > opening.len() + 2 {
                    let (distance, start) =
                        substring_distance(opening, &skeleton[..opening.len() + 3]);
                    if start <= 2 && (distance as f32) <= opening.len() as f32 * 0.3 {
                        let cut = (opening.len() + 2 - distance.min(2)).min(skeleton.len());
                        // Find the best cut: where the opening ends.
                        let mut best = (usize::MAX, cut);
                        for end in opening.len().saturating_sub(3)
                            ..=(opening.len() + 3).min(skeleton.len())
                        {
                            let d = substring_distance(opening, &skeleton[..end]).0
                                + end.abs_diff(opening.len());
                            if d < best.0 {
                                best = (d, end);
                            }
                        }
                        skeleton.drain(..best.1);
                        at.drain(..best.1);
                        stripped = true;
                    }
                }
            }
            if !stripped {
                break;
            }
        }
        if skeleton.len() < MIN_SKELETON {
            return Located::NotYet;
        }
        let n = skeleton.len();
        // Vote for diagonals (reference position minus heard position).
        let mut votes: HashMap<i64, u32> = HashMap::new();
        for i in 2..n {
            let Some(positions) =
                self.grams
                    .get(&gram(skeleton[i - 2], skeleton[i - 1], skeleton[i]))
            else {
                continue;
            };
            if positions.len() > MAX_GRAM_HITS {
                continue;
            }
            for &p in positions {
                *votes.entry((p as i64 - (i as i64 - 2)) / 4).or_default() += 1;
            }
        }
        let mut candidates: Vec<(i64, u32)> = votes.into_iter().filter(|(_, v)| *v >= 2).collect();
        candidates.sort_by_key(|c| std::cmp::Reverse(c.1));
        candidates.truncate(60);
        // Check the best candidates properly.
        let mut scored: Vec<(f32, usize, usize)> = Vec::new();
        for (bin, _) in candidates {
            let from = (bin * 4 - 6).max(0) as usize;
            let to = ((bin * 4) as usize + n + 10).min(self.skeleton.len());
            if from >= to {
                continue;
            }
            let (distance, start) = substring_distance(&skeleton, &self.skeleton[from..to]);
            let fit = distance as f32 / n as f32;
            let mut position = (from + start).min(self.word_of.len() - 1);
            // Recitation starts at a word's beginning. A match that starts on a
            // word's last sound is really the next word sharing that sound
            // (الرحيمِ مالك: the م is merged), so move to the next word.
            if position + 1 < self.word_of.len()
                && self.word_of[position + 1] != self.word_of[position]
            {
                position += 1;
            }
            let word = self.word_of[position] as usize;
            if !scored.iter().any(|s| s.1.abs_diff(word) < 6) {
                scored.push((fit, word, position));
            } else if let Some(s) = scored
                .iter_mut()
                .find(|s| s.1.abs_diff(word) < 6 && fit < s.0)
            {
                *s = (fit, word, position);
            }
        }
        if scored.is_empty() {
            return Located::NotYet;
        }
        let closeness = |word: usize| near.map_or(usize::MAX, |n| n.abs_diff(word));
        scored.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(closeness(a.1).cmp(&closeness(b.1)))
        });
        let (fit, word, _) = scored[0];
        if fit > MAX_FIT {
            return Located::NotYet;
        }
        let heard_from = at[0];
        let second = scored.get(1).map_or(1.0, |s| s.0);
        let nearby = near.is_some_and(|n| n.abs_diff(word) <= 300);
        if second - fit >= MIN_LEAD || (nearby && second - fit >= 0.02) {
            return Located::Found { word, heard_from };
        }
        // Equally good places: the nearer one is taken only once a lot has
        // been heard and it is close to where the reader is looking.
        if let Some(best_near) = scored
            .iter()
            .filter(|s| s.0 <= fit + 0.02)
            .min_by_key(|s| closeness(s.1))
            && near.is_some_and(|n| n.abs_diff(best_near.1) <= 300)
            && n >= 24
        {
            return Located::Found {
                word: best_near.1,
                heard_from,
            };
        }
        Located::Ambiguous
    }
}
