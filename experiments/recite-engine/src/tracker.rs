//! Follows a recitation word by word against the expected passage.
//!
//! The listener hears phonemes, never words, so it cannot "autocorrect" toward
//! the Quran. This tracker aligns that phoneme stream with the expected words
//! and is deliberately lenient about what it calls a mistake:
//!
//! * A word is `Wrong` only when clearly different consonants were heard with
//!   confidence, and what follows confirms the reciter moved on.
//! * A word is `Skipped` only when nothing of it was heard and the words after
//!   it were heard well.
//! * Anything merely unclear (mumbled, noisy, vowel-length or pausal-form
//!   differences) is accepted as `Unclear`, never counted as a mistake.
//! * Going back to repeat a word or restart an ayah is followed silently, and a
//!   word recited correctly on the second attempt becomes `Corrected`.
//! * After repeated trouble the tracker says it is `Lost` and withdraws its
//!   recent flags rather than marking every following word wrong.
use crate::{
    judge::{self, Slip, Sound},
    listener::{Activity, Phoneme},
    reference::Reference,
};

const UNIT: f32 = 10.0;
const INF: f32 = 1.0e9;
/// Expected words considered ahead of the current one.
const WINDOW: usize = 16;
/// Heard phonemes required after a word before it is judged correct.
const HOLD: usize = 4;
/// Heard phonemes required after a word before it may be flagged.
const HOLD_FLAG: usize = 14;
/// Model frames of silence (40 ms each) that also settle a completed word.
const SILENCE: u32 = 18;
/// A word whose alignment cost is at most this share of its weight is correct.
const GOOD: f32 = 0.40;
/// Above this share, with hard evidence, a word may be flagged.
const BAD: f32 = 0.55;
/// How far back a reciter may go to repeat (about a long ayah).
const REANCHOR_BACK: usize = 40;
const REANCHOR_AHEAD: usize = 45;
const REANCHOR_TAIL: usize = 24;
/// Found again this many words from where the place was lost: a jump.
const FAR: usize = 20;
const REANCHOR_MIN: usize = 8;
/// Sounds on each side of a word that are compared along with it.
const CONTEXT: usize = 3;
/// Heard phonemes required after a word before one changed sound is reported.
const HOLD_SLIP: usize = 6;
const REANCHOR_FIT: f32 = 0.20;
const REANCHOR_GAIN: f32 = 0.15;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Consonant,
    Long,
    Short,
    Nasal,
    Mark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Heard and matched.
    Correct,
    /// Not heard clearly enough to judge; accepted.
    Unclear,
    /// A different word was clearly heard.
    Wrong,
    /// Nothing of the word was heard; the reciter went past it.
    Skipped,
    /// Revealed by the reciter asking for a hint.
    Hinted,
    /// Flagged earlier, then recited correctly.
    Corrected,
}

impl Status {
    pub fn is_mistake(self) -> bool {
        matches!(self, Status::Wrong | Status::Skipped)
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The reciter has reached this word: reveal up to it, not yet judged.
    Heard { word: usize },
    /// A word has been judged.
    Word {
        word: usize,
        status: Status,
        /// What was heard for it, as phonemes (empty if nothing was).
        heard: Vec<u8>,
        /// The sounds that were changed, when the word itself was recognised.
        slips: Vec<Slip>,
        /// Another nearby word that matches what was heard (for `Wrong`).
        said: Option<usize>,
    },
    /// The reciter went back; `word` is expected next.
    Rewind { word: usize },
    /// The tracker lost the reciter's place; `word` is where it is waiting.
    Lost { word: usize },
    /// The place was found again; `word` is expected next.
    Found { word: usize },
    /// A flag on this word is withdrawn: the reciter had gone elsewhere.
    Withdrawn { word: usize },
    /// The whole passage has been recited.
    Finished,
}

impl Event {
    pub fn describe(&self, reference: &Reference) -> String {
        let name = |w: usize| {
            let word = &reference.words[w];
            format!("{}:{}.{} {}", word.surah, word.ayah, word.index, word.text)
        };
        match self {
            Event::Heard { word } => format!("heard up to {}", name(*word)),
            Event::Word {
                word,
                status,
                heard,
                slips,
                said,
            } => {
                let mut text = format!("{status:?}: {}", name(*word));
                if !heard.is_empty() {
                    text += &format!("  heard \"{}\"", reference.decode(heard));
                }
                for slip in slips {
                    text += &format!(
                        "  {:?} {} -> {} ({:.1})",
                        slip.kind,
                        reference.decode(&[slip.expected]),
                        reference.decode(&[slip.heard]),
                        slip.evidence
                    );
                }
                if let Some(said) = said {
                    text += &format!("  sounds like {}", name(*said));
                }
                text
            }
            Event::Rewind { word } => format!("went back to {}", name(*word)),
            Event::Lost { word } => format!("lost; waiting at {}", name(*word)),
            Event::Found { word } => format!("found again at {}", name(*word)),
            Event::Withdrawn { word } => format!("withdrew the flag on {}", name(*word)),
            Event::Finished => "finished".into(),
        }
    }
}

struct Slot {
    /// Index into the reference words; `None` for an optional opening phrase.
    word: Option<usize>,
    /// Acceptable pronunciations. An empty one means the slot may be left out.
    variants: Vec<Vec<u8>>,
    weight: f32,
    consonants: usize,
    /// The last word of its ayah.
    ayah_end: bool,
}

#[derive(Clone, Copy, Default, Debug)]
struct Fit {
    /// Heard span `[from, to)` aligned with this slot.
    from: usize,
    to: usize,
    cost: f32,
    /// Consonants that were clearly heard and do not belong to the word.
    hard: u32,
    /// Phonemes heard exactly as expected.
    matched: u32,
    confidence: f32,
    /// Expected phonemes of the chosen pronunciation that were reached.
    reached: usize,
    length: usize,
}

struct Costs {
    class: [Class; 64],
    confusable: Vec<(u8, u8)>,
    hamza: u8,
    waw: u8,
    ya: u8,
    noon: u8,
    meem: u8,
    ha: u8,
    ta: u8,
    long_of: [u8; 3],
    short_of: [u8; 3],
}

impl Costs {
    fn new(reference: &Reference) -> Self {
        let id = |c: char| {
            reference
                .tokens
                .iter()
                .position(|&t| t == c)
                .map_or(0, |i| i as u8 + 1)
        };
        let mut class = [Class::Mark; 64];
        for (i, &c) in reference.tokens.iter().enumerate() {
            class[i + 1] = match c {
                'ا' | 'ۦ' | 'ۥ' | 'ٲ' => Class::Long,
                'َ' | 'ُ' | 'ِ' | '\u{6ea}' | '\u{619}' => Class::Short,
                'ں' | '۾' => Class::Nasal,
                'ـ' | 'ڇ' | '\u{6dc}' => Class::Mark,
                _ => Class::Consonant,
            };
        }
        // Sounds a listener (human or model) readily confuses; a swap between
        // them alone is never evidence of a wrong word.
        let pairs = [
            ('ه', 'ح'),
            ('ع', 'ء'),
            ('ص', 'س'),
            ('ض', 'د'),
            ('ط', 'ت'),
            ('ق', 'ك'),
            ('ذ', 'ز'),
            ('ث', 'س'),
            ('ظ', 'ذ'),
            ('ظ', 'ز'),
            ('ض', 'ظ'),
            ('خ', 'غ'),
            ('ذ', 'د'),
            ('ص', 'ط'),
        ];
        Self {
            class,
            confusable: pairs.iter().map(|&(a, b)| (id(a), id(b))).collect(),
            hamza: id('ء'),
            waw: id('و'),
            ya: id('ي'),
            noon: id('ن'),
            meem: id('م'),
            ha: id('ه'),
            ta: id('ت'),
            long_of: [id('ا'), id('ۥ'), id('ۦ')],
            short_of: [id('َ'), id('ُ'), id('ِ')],
        }
    }

    fn class(&self, id: u8) -> Class {
        self.class[id as usize & 63]
    }

    fn sound(&self, id: u8) -> Sound {
        match self.class(id) {
            Class::Consonant => Sound::Consonant,
            Class::Short => Sound::Vowel,
            Class::Long => Sound::Long,
            Class::Nasal | Class::Mark => Sound::Other,
        }
    }

    fn same_vowel(&self, a: u8, b: u8) -> bool {
        (0..3).any(|i| {
            (a == self.long_of[i] && b == self.short_of[i])
                || (b == self.long_of[i] && a == self.short_of[i])
        })
    }

    fn glide(&self, consonant: u8, vowel: u8) -> bool {
        (consonant == self.waw && (vowel == self.long_of[1] || vowel == self.short_of[1]))
            || (consonant == self.ya && (vowel == self.long_of[2] || vowel == self.short_of[2]))
            || (consonant == self.hamza && vowel == self.long_of[0])
    }

    /// Cost of hearing `heard` where `expected` belongs.
    fn substitute(&self, expected: u8, heard: u8) -> f32 {
        if expected == heard {
            return 0.0;
        }
        use Class::*;
        match (self.class(expected), self.class(heard)) {
            (Consonant, Consonant) => {
                if self
                    .confusable
                    .iter()
                    .any(|&(a, b)| (a, b) == (expected, heard) || (b, a) == (expected, heard))
                {
                    5.0
                } else {
                    UNIT
                }
            }
            (Nasal, Nasal) => 1.0,
            (Nasal, Consonant) | (Consonant, Nasal) => {
                let c = if self.class(expected) == Consonant {
                    expected
                } else {
                    heard
                };
                if c == self.noon || c == self.meem {
                    2.0
                } else {
                    UNIT
                }
            }
            (Short, Short) => 3.0,
            (Long, Long) => 5.0,
            (Long, Short) | (Short, Long) => {
                if self.same_vowel(expected, heard) {
                    2.0
                } else {
                    4.0
                }
            }
            (Consonant, Long | Short) => {
                if self.glide(expected, heard) {
                    3.0
                } else {
                    UNIT
                }
            }
            (Long | Short, Consonant) => {
                if self.glide(heard, expected) {
                    3.0
                } else {
                    UNIT
                }
            }
            _ => UNIT,
        }
    }

    /// Cost of an extra heard phoneme.
    fn insert(&self, heard: u8, previous: Option<u8>) -> f32 {
        if previous == Some(heard) {
            return 0.5;
        }
        match self.class(heard) {
            Class::Mark => 0.0,
            Class::Short => 3.0,
            Class::Long => 4.0,
            Class::Nasal => 2.0,
            Class::Consonant => {
                if heard == self.hamza {
                    5.0
                } else {
                    UNIT
                }
            }
        }
    }

    /// Cost of an expected phoneme that was not heard.
    fn delete(&self, word: &[u8], i: usize) -> f32 {
        let p = word[i];
        if i > 0 && word[i - 1] == p {
            // Lengthening and doubling are tajweed, not a different word.
            return 0.0;
        }
        match self.class(p) {
            Class::Mark => 0.0,
            Class::Short => {
                if i + 1 == word.len() {
                    0.5
                } else {
                    3.0
                }
            }
            Class::Long => 4.0,
            Class::Nasal => 2.0,
            Class::Consonant => {
                if p == self.hamza {
                    if i == 0 { 2.0 } else { 6.0 }
                } else {
                    UNIT
                }
            }
        }
    }

    fn weight(&self, word: &[u8]) -> f32 {
        let mut total = 0.0;
        for (i, &p) in word.iter().enumerate() {
            if i > 0 && word[i - 1] == p {
                continue;
            }
            total += match self.class(p) {
                Class::Mark => 0.0,
                Class::Short => 3.0,
                Class::Long => 4.0,
                Class::Nasal => 2.0,
                Class::Consonant => UNIT,
            };
        }
        total.max(UNIT)
    }

    fn consonants(&self, word: &[u8]) -> usize {
        let mut n = 0;
        for (i, &p) in word.iter().enumerate() {
            if self.class(p) == Class::Consonant && !(i > 0 && word[i - 1] == p) {
                n += 1;
            }
        }
        n
    }
}

/// How much an edit against a heard phoneme counts, by the model's confidence.
fn trust(confidence: f32) -> f32 {
    ((confidence - 0.2) / 0.5).clamp(0.3, 1.0)
}

fn ids(heard: &[Phoneme]) -> Vec<u8> {
    heard.iter().map(|p| p.id).collect()
}

struct Alignment {
    fits: Vec<Fit>,
    /// Last slot the heard audio reached.
    last: usize,
    total: f32,
    /// (expected, heard) phoneme pairs along the path, 0 where one is absent.
    edits: Vec<(u8, u8)>,
}

pub struct Tracker {
    costs: Costs,
    slots: Vec<Slot>,
    position: usize,
    heard: Vec<Phoneme>,
    /// The last few sounds already accounted for.
    before: Vec<Phoneme>,
    statuses: Vec<Option<Status>>,
    revealed: usize,
    last_frame: u32,
    /// Where the audio already accounted for by judged words ends.
    explained: u32,
    strikes: u32,
    weak: u32,
    lost: bool,
    /// Flags to withdraw if the reciter is found far from where they were lost.
    doubtful: Vec<usize>,
    lost_at: usize,
    finished: bool,
}

impl Tracker {
    /// Follow reference words `[start, end)`.
    pub fn new(reference: &Reference, start: usize, end: usize) -> Self {
        let costs = Costs::new(reference);
        let end = end.min(reference.words.len());
        let mut slots = Vec::with_capacity(end.saturating_sub(start) + 8);
        let optional = |phonemes: Vec<u8>, costs: &Costs| Slot {
            word: None,
            weight: costs.weight(&phonemes),
            consonants: costs.consonants(&phonemes),
            variants: vec![phonemes, Vec::new()],
            ayah_end: false,
        };
        let basmala: Vec<u8> = reference.words[..4]
            .iter()
            .enumerate()
            .flat_map(|(i, w)| {
                if i == 3 {
                    w.paused.as_ref().unwrap_or(&w.connected).clone()
                } else {
                    w.connected.clone()
                }
            })
            .collect();
        for index in start..end {
            let word = &reference.words[index];
            if word.index == 1 {
                if index == start {
                    slots.push(optional(
                        reference.encode("ءَعُۥۥذُبِللَااهِمِنَششَيطَاانِررَجِۦۦم"),
                        &costs,
                    ));
                }
                if word.ayah == 1 && word.surah != 1 && word.surah != 9 {
                    slots.push(optional(basmala.clone(), &costs));
                }
            }
            let mut variants = vec![word.connected.clone()];
            if let Some(paused) = &word.paused {
                variants.push(paused.clone());
            }
            slots.push(Slot {
                word: Some(index),
                weight: costs.weight(&word.connected),
                consonants: costs.consonants(&word.connected),
                variants,
                ayah_end: reference
                    .words
                    .get(index + 1)
                    .is_none_or(|next| next.index == 1),
            });
        }
        let statuses = vec![None; slots.len()];
        Self {
            costs,
            slots,
            position: 0,
            heard: Vec::new(),
            before: Vec::new(),
            statuses,
            revealed: 0,
            last_frame: 0,
            explained: 0,
            strikes: 0,
            weak: 0,
            lost: false,
            doubtful: Vec::new(),
            lost_at: 0,
            finished: false,
        }
    }

    /// Drop heard phonemes that have been accounted for.
    fn consume(&mut self, count: usize) {
        if count > 0 {
            self.explained = self.heard[count - 1].end;
            self.before.extend(self.heard.drain(..count));
            let extra = self.before.len().saturating_sub(CONTEXT);
            self.before.drain(..extra);
        }
    }

    /// Whether slots `[from, to)` were probably spoken, just not recognised,
    /// in the audio before the heard phoneme at `index`. When the listener
    /// drops a word it still senses speech there (its "doubt"); when a word is
    /// truly skipped there is none. Only the second is a skip.
    fn spoken(&self, voiced: &[Activity], index: usize, from: usize, to: usize) -> bool {
        let sounds: usize = self.slots[from..to]
            .iter()
            .map(|slot| {
                let word = &slot.variants[0];
                (0..word.len())
                    .filter(|&i| i == 0 || word[i] != word[i - 1])
                    .count()
            })
            .sum();
        let Some(next) = self.heard.get(index) else {
            return false;
        };
        // Leave out the frames touching the neighbouring phonemes: the model
        // is always a little unsure right at a transition.
        let from = (self.explained as usize + 2).min(voiced.len());
        let to = (next.start as usize)
            .saturating_sub(1)
            .clamp(from, voiced.len());
        // Count frames where the model clearly sensed speech it would not name.
        // Brief doubt is normal between words; a dropped word leaves a run of
        // it about as long as the word's sounds.
        let doubt = voiced[from..to].iter().filter(|a| a.doubt >= 0.1).count() as f32;
        let spoken = doubt >= (1.2 * sounds as f32).max(4.0);
        if std::env::var_os("RECITE_DEBUG").is_some() {
            eprintln!(
                "        frames {from}..{to}: doubt {doubt:.2} for {sounds} missing sounds -> {}",
                if spoken {
                    "spoken but not recognised"
                } else {
                    "not spoken"
                }
            );
        }
        spoken
    }

    /// Follow from a word found by locating. The word before it is optional,
    /// because a located start can be one word late (when the first word was
    /// not heard clearly); it is never judged or revealed.
    pub fn located(reference: &Reference, word: usize, end: usize) -> Self {
        let first = word.saturating_sub(1);
        let mut tracker = Self::new(reference, first, end);
        if first < word
            && let Some(slot) = tracker.slots.iter().position(|s| s.word == Some(first))
        {
            tracker.slots[slot].word = None;
            tracker.slots[slot].variants.push(Vec::new());
        }
        // An opening phrase before the located word is optional anyway.
        tracker
    }

    fn word_at(&self, mut slot: usize) -> Option<usize> {
        while slot < self.slots.len() {
            if let Some(word) = self.slots[slot].word {
                return Some(word);
            }
            slot += 1;
        }
        None
    }

    /// The reference word expected next (the passage end when finished).
    pub fn position(&self) -> usize {
        self.word_at(self.position).unwrap_or_else(|| {
            self.slots
                .iter()
                .rev()
                .find_map(|s| s.word)
                .map_or(0, |w| w + 1)
        })
    }

    pub fn is_lost(&self) -> bool {
        self.lost
    }

    /// Align heard phonemes with consecutive slots. Every heard phoneme is
    /// used; the expected side may stop anywhere, including inside a word.
    fn align(&self, heard: &[Phoneme], first: usize, count: usize) -> Alignment {
        let m = heard.len();
        let slots = &self.slots[first..(first + count).min(self.slots.len())];
        let width = m + 1;
        let insert: Vec<f32> = (0..m)
            .map(|j| {
                self.costs
                    .insert(heard[j].id, j.checked_sub(1).map(|p| heard[p].id))
                    * trust(heard[j].conf)
            })
            .collect();
        let mut bounds: Vec<Vec<f32>> = Vec::with_capacity(slots.len() + 1);
        let mut start = vec![INF; width];
        start[0] = 0.0;
        bounds.push(start);
        let mut tables: Vec<Vec<Vec<f32>>> = Vec::with_capacity(slots.len());
        let mut choice: Vec<Vec<u8>> = Vec::with_capacity(slots.len());
        // (cost, slot, variant, row)
        let mut best = (INF, 0usize, 0usize, 0usize);
        for (k, slot) in slots.iter().enumerate() {
            let bound = &bounds[k];
            let mut next = vec![INF; width];
            let mut pick = vec![0u8; width];
            let mut slot_tables = Vec::with_capacity(slot.variants.len());
            for (v, word) in slot.variants.iter().enumerate() {
                let n = word.len();
                let mut d = vec![INF; (n + 1) * width];
                d[0] = bound[0];
                for j in 1..width {
                    d[j] = bound[j].min(d[j - 1] + insert[j - 1]);
                }
                for i in 1..=n {
                    let delete = self.costs.delete(word, i - 1);
                    let (above, row) = d.split_at_mut(i * width);
                    let above = &above[(i - 1) * width..];
                    row[0] = above[0] + delete;
                    for j in 1..width {
                        let h = heard[j - 1];
                        let mut sub = self.costs.substitute(word[i - 1], h.id);
                        if sub > 0.0 {
                            sub *= trust(h.conf);
                        }
                        row[j] = (above[j - 1] + sub)
                            .min(above[j] + delete)
                            .min(row[j - 1] + insert[j - 1]);
                    }
                    let end = row[m];
                    if end <= best.0 {
                        best = (end, k, v, i);
                    }
                }
                if n == 0 && d[m] < best.0 && k == 0 {
                    best = (d[m], k, v, 0);
                }
                for j in 0..width {
                    let value = d[n * width + j];
                    if value < next[j] {
                        next[j] = value;
                        pick[j] = v as u8;
                    }
                }
                slot_tables.push(d);
            }
            tables.push(slot_tables);
            choice.push(pick);
            bounds.push(next);
        }
        // Trace the best path back, collecting what each slot was aligned with.
        let mut fits = vec![Fit::default(); slots.len()];
        if slots.is_empty() || best.0 >= INF {
            return Alignment {
                fits,
                last: 0,
                total: INF,
                edits: Vec::new(),
            };
        }
        let (total, last, mut v, mut i) = best;
        let mut k = last;
        let mut j = m;
        let mut edits = Vec::new();
        // Sound after the final word of the window is not part of that word.
        let mut trailing = true;
        let mut trail = 0.0;
        fits[k].to = m;
        fits[k].reached = i;
        fits[k].length = slots[k].variants[v].len();
        loop {
            let word = &slots[k].variants[v];
            let d = &tables[k][v];
            let here = d[i * width + j];
            if i == 0 {
                // Stray sounds between two words are counted with the later
                // word, so a well-heard word never swallows what follows it.
                if j > 0 && (d[j - 1] + insert[j - 1] - here).abs() < 1e-3 {
                    // An extra heard phoneme before this word's first sound.
                    edits.push((0, heard[j - 1].id));
                    j -= 1;
                    continue;
                }
                fits[k].from = j;
                fits[k].cost = if fits[k].reached == fits[k].length {
                    bounds[k + 1].get(fits[k].to).copied().unwrap_or(INF)
                } else {
                    total
                } - bounds[k][j];
                if k == last {
                    fits[k].cost = total - trail - bounds[k][j];
                }
                if k == 0 {
                    break;
                }
                k -= 1;
                v = choice[k][j] as usize;
                i = slots[k].variants[v].len();
                fits[k].to = j;
                fits[k].reached = i;
                fits[k].length = i;
                continue;
            }
            let delete = self.costs.delete(word, i - 1);
            if j > 0 {
                let h = heard[j - 1];
                let raw = self.costs.substitute(word[i - 1], h.id);
                let sub = if raw > 0.0 { raw * trust(h.conf) } else { 0.0 };
                if (d[(i - 1) * width + j - 1] + sub - here).abs() < 1e-3 {
                    if raw == 0.0 {
                        fits[k].matched += 1;
                    } else if raw >= UNIT
                        && h.conf >= 0.6
                        && self.costs.class(h.id) == Class::Consonant
                    {
                        fits[k].hard += 1;
                    }
                    trailing = false;
                    fits[k].confidence += h.conf;
                    edits.push((word[i - 1], h.id));
                    i -= 1;
                    j -= 1;
                    continue;
                }
            }
            if (d[(i - 1) * width + j] + delete - here).abs() < 1e-3 {
                // A sound that was not heard is weak evidence: the listener
                // drops sounds far more often than it invents them. Only
                // sounds that were heard and do not belong count as `hard`.
                trailing = false;
                edits.push((word[i - 1], 0));
                i -= 1;
                continue;
            }
            // An extra heard phoneme inside the word.
            let h = heard[j - 1];
            if trailing && i == fits[k].length {
                fits[k].to = j - 1;
                trail += insert[j - 1];
                edits.push((0, h.id));
                j -= 1;
                continue;
            }
            if self.costs.insert(h.id, None) >= UNIT && h.conf >= 0.6 {
                fits[k].hard += 1;
            }
            fits[k].confidence += h.conf;
            edits.push((0, h.id));
            j -= 1;
        }
        edits.reverse();
        for fit in &mut fits {
            let n = fit.to.saturating_sub(fit.from);
            fit.confidence = if n > 0 {
                fit.confidence / n as f32
            } else {
                0.0
            };
        }
        Alignment {
            fits,
            last,
            total,
            edits,
        }
    }

    /// How well heard phonemes fit the passage starting at `slot`, as a share
    /// of what ignoring them all would cost (0 is a perfect fit).
    fn fit_from(&self, heard: &[Phoneme], slot: usize) -> f32 {
        let all: f32 = heard
            .iter()
            .map(|p| self.costs.insert(p.id, None).max(3.0))
            .sum();
        if heard.is_empty() || all <= 0.0 {
            return INF;
        }
        // Skip an optional opening so the comparison starts on a real word.
        self.align(heard, slot, 10).total / all
    }

    /// Look for a place nearby that what was just heard fits clearly better.
    fn reanchor(&self, tail: &[Phoneme], back: usize, ahead: usize) -> Option<usize> {
        let tail = &tail[..tail.len().min(REANCHOR_TAIL)];
        if tail.len() < REANCHOR_MIN {
            return None;
        }
        let here = self.fit_from(tail, self.position);
        let from = self.position.saturating_sub(back);
        let to = (self.position + ahead).min(self.slots.len());
        let mut best: Option<(f32, usize)> = None;
        for slot in from..to {
            if slot == self.position || self.slots[slot].word.is_none() {
                continue;
            }
            // Jumping ahead past several words is a big claim (they would all
            // be marked skipped), so it needs more heard evidence than going
            // back or stepping over a word or two.
            if slot > self.position + 3 && tail.len() < REANCHOR_TAIL - 4 {
                continue;
            }
            let fit = self.fit_from(tail, slot);
            let nearer =
                |other: usize| slot.abs_diff(self.position) < other.abs_diff(self.position);
            if best.is_none_or(|(f, s)| fit < f - 0.03 || (fit < f + 0.03 && nearer(s))) {
                best = Some((fit, slot));
            }
        }
        best.filter(|&(fit, _)| fit <= REANCHOR_FIT && here - fit >= REANCHOR_GAIN)
            .map(|(_, slot)| slot)
    }

    /// A nearby word that matches what was heard, to explain a wrong word.
    fn sounds_like(&self, heard: &[Phoneme], except: usize) -> Option<usize> {
        if heard.len() < 3 {
            return None;
        }
        let from = self.position.saturating_sub(40);
        let to = (self.position + 80).min(self.slots.len());
        let mut best: Option<(f32, usize)> = None;
        for slot in from..to {
            let Some(word) = self.slots[slot].word else {
                continue;
            };
            if slot == except {
                continue;
            }
            let alignment = self.align(heard, slot, 1);
            let fit = alignment.fits[0];
            if fit.reached != fit.length || fit.from != 0 {
                continue;
            }
            let share = alignment.total / self.slots[slot].weight;
            if share <= 0.25 && best.is_none_or(|(b, _)| share < b) {
                best = Some((share, word));
            }
        }
        best.map(|(_, word)| word)
    }

    fn commit(
        &mut self,
        slot: usize,
        status: Status,
        heard: Vec<u8>,
        said: Option<usize>,
        events: &mut Vec<Event>,
    ) {
        self.commit_with(slot, status, heard, Vec::new(), said, events);
    }

    fn commit_with(
        &mut self,
        slot: usize,
        status: Status,
        heard: Vec<u8>,
        slips: Vec<Slip>,
        said: Option<usize>,
        events: &mut Vec<Event>,
    ) {
        let Some(word) = self.slots[slot].word else {
            return;
        };
        let previous = self.statuses[slot];
        let status = match (previous, status) {
            (Some(Status::Wrong | Status::Skipped | Status::Corrected), Status::Correct) => {
                Status::Corrected
            }
            // A second pass never downgrades a word already recited well.
            (Some(Status::Correct), Status::Unclear) => Status::Correct,
            // Nor does an unclear second pass erase a mistake heard clearly.
            (Some(previous @ (Status::Wrong | Status::Skipped)), Status::Unclear) => previous,
            (Some(Status::Hinted), Status::Correct | Status::Unclear) => Status::Hinted,
            _ => status,
        };
        self.statuses[slot] = Some(status);
        events.push(Event::Word {
            word,
            status,
            heard,
            slips,
            said,
        });
    }

    fn enter_lost(&mut self, events: &mut Vec<Event>) {
        // Flags raised just before losing the place may only mean the reciter
        // went somewhere else. Remember them: they are withdrawn if the place
        // is found far away, and kept if the reciter carries on nearby.
        self.doubtful.clear();
        let mut slot = self.position;
        while slot > 0 && self.doubtful.len() < 3 {
            slot -= 1;
            match self.statuses[slot] {
                Some(Status::Wrong) => self.doubtful.push(slot),
                Some(Status::Unclear) => {}
                _ => break,
            }
        }
        self.lost_at = self.position;
        self.lost = true;
        self.strikes = 0;
        self.weak = 0;
        if let Some(word) = self.word_at(self.position) {
            events.push(Event::Lost { word });
        }
    }

    fn step(&mut self, silence: u32, voiced: &[Activity], events: &mut Vec<Event>) -> bool {
        if self.position >= self.slots.len() {
            if !self.finished {
                self.finished = true;
                events.push(Event::Finished);
            }
            return false;
        }
        if self.heard.is_empty() {
            return false;
        }
        if self.lost {
            if self.heard.len() > 60 {
                self.heard.drain(..self.heard.len() - 40);
            }
            let tail_from = self.heard.len().saturating_sub(REANCHOR_TAIL);
            let tail = self.heard[tail_from..].to_vec();
            let here = self.fit_from(&tail, self.position);
            let found = if tail.len() >= REANCHOR_MIN && here <= REANCHOR_FIT {
                Some(self.position)
            } else {
                self.reanchor(&tail, 60, 90)
            };
            let Some(slot) = found else {
                return false;
            };
            self.consume(tail_from);
            self.position = slot;
            self.lost = false;
            if slot.abs_diff(self.lost_at) > FAR {
                events.extend(self.withdraw_doubtful());
            }
            self.doubtful.clear();
            if let Some(word) = self.word_at(slot) {
                events.push(Event::Found { word });
            }
            return true;
        }
        let alignment = self.align(&self.heard, self.position, WINDOW);
        if alignment.total >= INF {
            return false;
        }
        // Reveal a word once it has been said, before it is judged: when its
        // last sound was heard, or the next word has begun. Revealing it part
        // way through showed the rest of the word to someone reciting from
        // memory before they had said it. (Display only: judging is unaffected.)
        for k in 0..=alignment.last {
            let fit = alignment.fits[k];
            let slot = self.position + k;
            let reached = k < alignment.last || fit.reached == fit.length;
            if reached
                && fit.matched >= 1
                && fit.cost / self.slots[slot].weight <= 0.5
                && slot + 1 > self.revealed
                && let Some(word) = self.slots[slot].word
            {
                self.revealed = slot + 1;
                events.push(Event::Heard { word });
            }
        }
        let fit = alignment.fits[0];
        let slot = self.position;
        // A long madd produces no new sounds either, but it is not silence.
        let since = (self.last_frame as usize + 4).min(voiced.len());
        let sounding = voiced[since..].iter().filter(|a| a.voiced).count() * 2 > silence as usize;
        let quiet = if sounding {
            silence >= SILENCE * 6
        } else {
            silence >= SILENCE
        };
        // A word whose ending was lost (to noise, or a soft final letter)
        // still counts as finished once the reciter has clearly stopped.
        let complete = alignment.last > 0
            || fit.reached == fit.length
            || (quiet && alignment.last == 0 && fit.reached * 10 >= fit.length * 6)
            // After a long stop (over two seconds), whatever part of the word
            // came through is all there will be.
            || (quiet && silence >= SILENCE * 3 && alignment.last == 0 && fit.to - fit.from >= 2);
        if std::env::var_os("RECITE_DEBUG").is_some() && self.heard.len() < 12 {
            eprintln!(
                "        step: slot {slot} silence {silence} reached {}/{} last {} span {}..{} of {} cost {:.1}",
                fit.reached,
                fit.length,
                alignment.last,
                fit.from,
                fit.to,
                self.heard.len(),
                fit.cost
            );
        }
        if !complete {
            return false;
        }
        if alignment.last == 0 && fit.reached < fit.length && self.slots[slot].word.is_some() {
            // Only part of the word came through before the reciter stopped:
            // too little to judge, so it is accepted.
            let heard = ids(&self.heard[fit.from..fit.to]);
            self.consume(fit.to);
            self.position += 1;
            self.commit(slot, Status::Unclear, heard, None, events);
            return true;
        }
        let after = self.heard.len() - fit.to;
        if after < HOLD && !quiet {
            return false;
        }
        let optional = self.slots[slot].word.is_none();
        let share = fit.cost / self.slots[slot].weight;
        if optional {
            self.consume(fit.to);
            self.position += 1;
            return true;
        }
        // At the very end of the passage there is no next word to take what
        // is recited afterwards (going back to repeat): that is not this word.
        if slot + 1 == self.slots.len() && fit.to - fit.from > fit.length + 5 {
            let status = if fit.matched as usize * 10 >= fit.length * 5 {
                Status::Correct
            } else {
                Status::Unclear
            };
            let heard = ids(&self.heard[fit.from..fit.from + fit.length]);
            self.consume(fit.to);
            self.position += 1;
            self.commit(slot, status, heard, None, events);
            return true;
        }
        // Was one of the word's sounds changed?
        let slips = if fit.to > fit.from {
            let left = &self.heard[..fit.from];
            let before: Vec<Phoneme> = self.before.iter().chain(left).copied().collect();
            let costs = &self.costs;
            judge::slips(
                &judge::Context {
                    variants: &self.slots[slot].variants,
                    before: &before[before.len().saturating_sub(CONTEXT)..],
                    heard: &self.heard[fit.from..fit.to],
                    after: &self.heard[fit.to..(fit.to + CONTEXT).min(self.heard.len())],
                    voiced,
                    hamza: costs.hamza,
                    noon: costs.noon,
                    ayah_end: self.slots[slot].ayah_end,
                    stopped_ta: costs.ha,
                    ta: costs.ta,
                    sound: &|p| costs.sound(p),
                },
                judge::limits(),
            )
        } else {
            Vec::new()
        };
        let recognised = share <= GOOD && fit.matched >= 1;
        if recognised && slips.is_empty() {
            let heard = ids(&self.heard[fit.from..fit.to]);
            self.consume(fit.to);
            self.position += 1;
            self.strikes = 0;
            self.weak = 0;
            self.commit(slot, Status::Correct, heard, None, events);
            return true;
        }
        if recognised && after < HOLD_SLIP && !quiet {
            return false;
        }
        // The word was clearly this one, with a sound changed, and the reciter
        // went on to the next word as expected.
        let carried_on = quiet
            || (alignment.last >= 1
                && alignment.fits[1].matched >= 2
                && alignment.fits[1].cost / self.slots[slot + 1].weight <= GOOD);
        if recognised && carried_on {
            let heard = ids(&self.heard[fit.from..fit.to]);
            self.consume(fit.to);
            self.position += 1;
            self.strikes = 0;
            self.weak = 0;
            self.commit_with(slot, Status::Wrong, heard, slips, None, events);
            return true;
        }
        let contradicted = !slips.is_empty();
        // Something is off. Wait for more evidence before deciding what.
        if after < HOLD_FLAG && !quiet {
            return false;
        }
        let span = fit.to - fit.from;
        if std::env::var_os("RECITE_DEBUG").is_some() {
            eprintln!(
                "      ? slot {slot} share {share:.2} hard {} matched {} conf {:.2} span {}..{} of {} reached {}/{} last {} weight {}",
                fit.hard,
                fit.matched,
                fit.confidence,
                fit.from,
                fit.to,
                self.heard.len(),
                fit.reached,
                fit.length,
                alignment.last,
                self.slots[slot].weight
            );
            eprintln!(
                "        heard {:?}",
                self.heard
                    .iter()
                    .map(|p| (p.id, (p.conf * 100.0) as u32))
                    .collect::<Vec<_>>()
            );
            eprintln!("        edits {:?}", alignment.edits);
            for (k, f) in alignment.fits.iter().enumerate().take(alignment.last + 1) {
                eprintln!(
                    "        fit {k}: {}..{} cost {:.1} variants {:?}",
                    f.from,
                    f.to,
                    f.cost,
                    self.slots[slot + k].variants
                );
            }
        }
        // "Missing" means nothing was heard in the word's place. A few stray
        // sounds do not count; more than that and something was said there.
        let missing = span == 0 || (span <= 2 && fit.matched == 0 && share >= 0.8);
        let different = contradicted
            || (fit.confidence >= 0.55
                && ((fit.hard >= 3 && share > GOOD)
                    || (fit.hard >= 2 && share > 0.5)
                    || (fit.hard >= 1 && self.slots[slot].consonants <= 2 && share > BAD)));
        {
            // Before judging the word itself, see whether the reciter simply
            // went somewhere else: back to repeat, or ahead past this word.
            let tail = self.heard[fit.from..].to_vec();
            if let Some(target) = self.reanchor(&tail, REANCHOR_BACK, REANCHOR_AHEAD) {
                let spoken = target > slot && self.spoken(voiced, fit.from, slot, target);
                self.consume(fit.from);
                if target < slot {
                    self.position = target;
                    self.strikes = 0;
                    self.weak = 0;
                    if let Some(word) = self.word_at(target) {
                        events.push(Event::Rewind { word });
                    }
                } else {
                    // Speech that nothing accounts for means the words may have
                    // been said and not recognised: do not call that a skip.
                    // Part of the first word was heard as it should be: it was
                    // said, just not caught in full.
                    let partly = fit.matched >= 2 && share <= 0.65;
                    for skipped in slot..target {
                        let status = if spoken || (partly && skipped == slot) {
                            Status::Unclear
                        } else {
                            Status::Skipped
                        };
                        self.commit(skipped, status, Vec::new(), None, events);
                    }
                    self.position = target;
                    self.strikes = 0;
                    self.weak = 0;
                }
                return true;
            }
        }
        if missing {
            // Only a skip if the words after it were themselves heard well.
            let followed: u32 = alignment.fits[1..=alignment.last]
                .iter()
                .map(|f| f.matched)
                .sum();
            let next_good =
                alignment.last >= 1 && alignment.fits[1].cost / self.slots[slot + 1].weight <= GOOD;
            if followed >= 5 && next_good && !self.spoken(voiced, fit.to, slot, slot + 1) {
                self.consume(fit.to);
                self.position += 1;
                self.strikes = 0;
                self.commit(slot, Status::Skipped, Vec::new(), None, events);
                return true;
            }
        }
        if different || missing {
            self.strikes += 1;
            if self.strikes >= 3 {
                self.consume(fit.to);
                self.enter_lost(events);
                return true;
            }
            if different {
                let heard: Vec<Phoneme> = self.heard[fit.from..fit.to].to_vec();
                let said = self.sounds_like(&heard, slot);
                self.consume(fit.to);
                self.position += 1;
                self.commit_with(slot, Status::Wrong, ids(&heard), slips, said, events);
                return true;
            }
        }
        // Not clear enough to call: accept it and move on.
        self.weak += 1;
        if self.weak >= 5 {
            self.consume(fit.to);
            self.enter_lost(events);
            return true;
        }
        let heard = ids(&self.heard[fit.from..fit.to]);
        self.consume(fit.to);
        self.position += 1;
        self.commit(slot, Status::Unclear, heard, None, events);
        true
    }

    /// Where each word of the passage falls in a complete recording of it:
    /// `(word, first frame, last frame)` for every word that was heard.
    pub fn word_spans(&self, heard: &[Phoneme]) -> Vec<(usize, u32, u32)> {
        let alignment = self.align(heard, 0, self.slots.len());
        let mut spans = Vec::new();
        if alignment.total >= INF {
            return spans;
        }
        for (k, fit) in alignment.fits.iter().enumerate().take(alignment.last + 1) {
            if let Some(word) = self.slots[k].word
                && fit.to > fit.from
            {
                spans.push((word, heard[fit.from].start, heard[fit.to - 1].end));
            }
        }
        spans
    }

    /// Phoneme-level comparison of a complete recording with the passage:
    /// `(expected, heard)` pairs, 0 where one side has nothing.
    pub fn edits(&self, heard: &[Phoneme]) -> Vec<(u8, u8)> {
        self.align(heard, 0, self.slots.len()).edits
    }

    /// Feed newly heard phonemes. `voiced` is the listener's speech activity
    /// for every frame so far, and `now` its current frame, which lets silence
    /// settle the last word before a pause.
    pub fn push(&mut self, heard: &[Phoneme], voiced: &[Activity], now: u32) -> Vec<Event> {
        let mut events = Vec::new();
        for phoneme in heard {
            // Barely audible guesses are noise more often than speech.
            if phoneme.conf < 0.3 {
                continue;
            }
            self.heard.push(*phoneme);
            self.last_frame = phoneme.end;
        }
        if self.heard.len() > 200 {
            self.heard.drain(..self.heard.len() - 160);
        }
        let silence = now.saturating_sub(self.last_frame);
        let mut guard = 0;
        while self.step(silence, voiced, &mut events) && guard < 400 {
            guard += 1;
        }
        events
    }

    /// Withdraw the flags raised just before the place was lost: the reciter
    /// turned out to have gone elsewhere, so they were not mistakes here.
    pub fn withdraw_doubtful(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for slot in std::mem::take(&mut self.doubtful) {
            if self.statuses[slot] == Some(Status::Wrong) {
                self.statuses[slot] = Some(Status::Unclear);
                if let Some(word) = self.slots[slot].word {
                    events.push(Event::Withdrawn { word });
                }
            }
        }
        events
    }

    /// Reveal the next word as a hint and move past it.
    pub fn hint(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while self.position < self.slots.len() && self.slots[self.position].word.is_none() {
            self.position += 1;
        }
        if self.position < self.slots.len() {
            let slot = self.position;
            self.heard.clear();
            self.before.clear();
            self.position += 1;
            self.lost = false;
            self.strikes = 0;
            self.weak = 0;
            self.commit(slot, Status::Hinted, Vec::new(), None, &mut events);
        }
        if self.position >= self.slots.len() && !self.finished {
            self.finished = true;
            events.push(Event::Finished);
        }
        events
    }

    /// Continue from a given reference word (for example after the reciter
    /// taps a word).
    pub fn seek(&mut self, word: usize) {
        if let Some(slot) = self.slots.iter().position(|s| s.word == Some(word)) {
            self.position = slot;
            self.heard.clear();
            self.before.clear();
            self.lost = false;
            self.strikes = 0;
            self.weak = 0;
            self.finished = false;
        }
    }
}
