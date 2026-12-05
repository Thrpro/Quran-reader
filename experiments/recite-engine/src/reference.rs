//! The Quran as phoneme sequences per word (Hafs), loaded from the reference
//! file that accompanies the listener model.
use crate::listener::Result;
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
struct RawInventory {
    tokens: String,
}
#[derive(Deserialize)]
struct RawAyah {
    s: u32,
    a: u32,
    w: Vec<String>,
    p: String,
    o: Vec<usize>,
    iso: Vec<String>,
}
#[derive(Deserialize)]
struct RawReference {
    inventory: RawInventory,
    ayahs: Vec<RawAyah>,
}

pub struct Word {
    pub surah: u32,
    pub ayah: u32,
    /// 1-based position inside its ayah.
    pub index: u32,
    pub text: String,
    /// Phonemes when recited connected to the following word.
    pub connected: Vec<u8>,
    /// Phonemes when the reciter stops on this word, if that differs.
    pub paused: Option<Vec<u8>>,
}

pub struct Reference {
    pub tokens: Vec<char>,
    pub words: Vec<Word>,
    /// (surah, ayah, first word, word count), in mushaf order.
    pub ayahs: Vec<(u32, u32, usize, usize)>,
}

impl Reference {
    pub fn open(path: &Path) -> Result<Self> {
        Self::parse(&std::fs::read(path)?)
    }

    /// The same, from a file already read (and checked) by the caller.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let raw: RawReference = serde_json::from_slice(bytes)?;
        let tokens: Vec<char> = raw.inventory.tokens.chars().collect();
        let id = |c: char| -> Result<u8> {
            tokens
                .iter()
                .position(|&t| t == c)
                .map(|i| i as u8 + 1)
                .ok_or_else(|| format!("Unknown phoneme {c:?} in the reference").into())
        };
        let encode = |s: &str| s.chars().map(id).collect::<Result<Vec<u8>>>();
        let mut words = Vec::with_capacity(78_000);
        let mut ayahs = Vec::with_capacity(raw.ayahs.len());
        for ayah in raw.ayahs {
            let all = encode(&ayah.p)?;
            if ayah.o.len() != ayah.w.len() || ayah.iso.len() != ayah.w.len() {
                return Err(format!("Malformed reference ayah {}:{}", ayah.s, ayah.a).into());
            }
            ayahs.push((ayah.s, ayah.a, words.len(), ayah.w.len()));
            for (i, text) in ayah.w.into_iter().enumerate() {
                let end = ayah.o.get(i + 1).copied().unwrap_or(all.len());
                let start = ayah.o[i];
                if start > end || end > all.len() {
                    return Err(format!("Malformed reference ayah {}:{}", ayah.s, ayah.a).into());
                }
                let connected = all[start..end].to_vec();
                let paused = encode(&ayah.iso[i])?;
                words.push(Word {
                    surah: ayah.s,
                    ayah: ayah.a,
                    index: i as u32 + 1,
                    text,
                    paused: (paused != connected).then_some(paused),
                    connected,
                });
            }
        }
        Ok(Self {
            tokens,
            words,
            ayahs,
        })
    }

    pub fn encode(&self, text: &str) -> Vec<u8> {
        text.chars()
            .filter_map(|c| {
                self.tokens
                    .iter()
                    .position(|&t| t == c)
                    .map(|i| i as u8 + 1)
            })
            .collect()
    }

    pub fn decode(&self, ids: &[u8]) -> String {
        ids.iter()
            .filter_map(|&i| self.tokens.get((i as usize).checked_sub(1)?))
            .collect()
    }

    /// Phonemes as readable Arabic: long vowels as their letters, doubled
    /// letters with shadda, sukun where no vowel follows. A close spelling of
    /// the sounds, not mushaf orthography.
    pub fn spell(&self, ids: &[u8]) -> String {
        let heard: Vec<char> = ids
            .iter()
            .filter_map(|&i| self.tokens.get((i as usize).checked_sub(1)?).copied())
            // Marks of manner (qalqala, sakt, imala length) have no letter.
            .filter(|c| !matches!(c, 'ڇ' | '\u{6dc}' | 'ـ'))
            .collect();
        let nasal: Vec<bool> = heard.iter().map(|c| matches!(c, 'ں' | '۾')).collect();
        let sounds: Vec<char> = heard
            .into_iter()
            .map(|c| match c {
                'ں' => 'ن',
                '۾' => 'م',
                'ٲ' => 'ا',
                c => c,
            })
            .collect();
        let short = |c: char| matches!(c, 'َ' | 'ُ' | 'ِ' | '\u{6ea}' | '\u{619}');
        let long = |c: char| matches!(c, 'ا' | 'ۥ' | 'ۦ');
        let mut out = String::new();
        let mut i = 0;
        while i < sounds.len() {
            let c = sounds[i];
            let mut run = 1;
            while sounds.get(i + run) == Some(&c) {
                run += 1;
            }
            i += run;
            if long(c) {
                out.push(match c {
                    'ۥ' => 'و',
                    'ۦ' => 'ي',
                    _ => 'ا',
                });
            } else if short(c) {
                out.push(c);
            } else {
                let next = sounds.get(i).copied();
                out.push(match (c, next) {
                    ('ء', Some('ِ')) => 'إ',
                    ('ء', Some('َ' | 'ُ')) => 'أ',
                    _ => c,
                });
                // A held nasal is one letter, not a doubled one.
                if run > 1 && !nasal[i - run] {
                    out.push('\u{651}');
                }
                // Sukun inside the word; a final letter is left bare.
                if next.is_some_and(|n| !short(n) && !long(n)) {
                    out.push('\u{652}');
                }
            }
        }
        out
    }

    /// Index of the first word of an ayah.
    pub fn ayah_start(&self, surah: u32, ayah: u32) -> Option<usize> {
        self.ayahs
            .iter()
            .find(|a| a.0 == surah && a.1 == ayah)
            .map(|a| a.2)
    }
}
