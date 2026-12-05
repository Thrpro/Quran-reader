//! What the mushaf should show during a recitation session: which words are
//! still hidden, and how each recited word was judged. The renderer reads this
//! while drawing a page; the session updates it as words are heard.
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A different word was clearly heard here.
    Wrong,
    /// The word was left out.
    Skipped,
    /// Revealed because the reciter asked for a hint.
    Hinted,
    /// Flagged first, then recited correctly.
    Corrected,
}

#[derive(Clone, Default)]
pub struct ReciteView {
    /// Recitation words (engine numbering, markers excluded) in this session.
    pub start: usize,
    pub end: usize,
    /// Words before this one in the session are shown.
    pub revealed: usize,
    /// Hide the words not yet recited (memorisation). When off, the page is
    /// shown in full and only the marks are drawn.
    pub hide: bool,
    /// The word the reciter is expected to say next.
    pub current: Option<usize>,
    pub marks: HashMap<usize, Mark>,
    /// Number of ayahs before each surah, for turning word ids into indices.
    pub ayah_base: Vec<u32>,
}

/// One word of a page line, in recitation terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageWord {
    /// A recited word: engine words `first..=last`. Almost always one word;
    /// see [`JOINED`] for the exception.
    Word { first: usize, last: usize },
    /// The ayah-number ornament after the word with this engine index.
    Marker(usize),
}

/// Ayahs whose last mushaf word is two words in the recitation reference.
/// The mushaf writes «إِلْ يَاسِينَ» (37:130) as one word, the reference as
/// «إِلْ» and «يَاسِينَ». Without counting it, every recitation word from
/// there to the end of the Quran was drawn on the mushaf word after it.
const JOINED: &[(u32, u32)] = &[(37, 130)];

impl ReciteView {
    /// Map a mushaf word (its source id and ayah) onto recitation numbering.
    /// Source ids count every word and every ayah-number ornament in order.
    pub fn page_word(&self, id: u32, surah: u32, ayah: u32, text: &str) -> Option<PageWord> {
        let base = *self.ayah_base.get(surah as usize - 1)?;
        let ayahs_before = base + ayah - 1;
        let here = JOINED.contains(&(surah, ayah));
        // Each joined word earlier in the Quran adds one recitation word.
        let extra = JOINED
            .iter()
            .filter(|&&place| place < (surah, ayah))
            .count();
        let index = (id as usize).checked_sub(1 + ayahs_before as usize)? + extra;
        if text.starts_with('\u{6dd}') {
            // The ornament follows the second half of a joined last word.
            Some(PageWord::Marker(index.checked_sub(1)? + here as usize))
        } else if here && text.trim().contains(' ') {
            Some(PageWord::Word {
                first: index,
                last: index + 1,
            })
        } else {
            Some(PageWord::Word {
                first: index,
                last: index,
            })
        }
    }

    pub fn is_hidden(&self, word: PageWord) -> bool {
        if !self.hide {
            return false;
        }
        // A joined word stays covered until all of it has been recited.
        let index = match word {
            PageWord::Word { last, .. } | PageWord::Marker(last) => last,
        };
        (self.start..self.end).contains(&index) && index >= self.revealed
    }

    /// Whether this is the word the reciter is expected to say next.
    pub fn is_current(&self, word: PageWord) -> bool {
        match word {
            PageWord::Word { first, last } => {
                self.current.is_some_and(|c| (first..=last).contains(&c))
            }
            PageWord::Marker(_) => false,
        }
    }

    pub fn mark(&self, word: PageWord) -> Option<Mark> {
        match word {
            PageWord::Word { first, last } => {
                (first..=last).find_map(|i| self.marks.get(&i).copied())
            }
            PageWord::Marker(_) => None,
        }
    }

    pub fn ayah_base(verse_counts: impl Iterator<Item = u32>) -> Vec<u32> {
        let mut total = 0;
        verse_counts
            .map(|count| {
                let base = total;
                total += count;
                base
            })
            .collect()
    }
}

static CURRENT: std::sync::Mutex<Option<std::sync::Arc<ReciteView>>> = std::sync::Mutex::new(None);

/// Share the latest view with the render worker.
pub fn publish(view: Option<std::sync::Arc<ReciteView>>) {
    if let Ok(mut current) = CURRENT.lock() {
        *current = view;
    }
}

/// The view the renderer should draw, if a session is showing.
pub fn current() -> Option<std::sync::Arc<ReciteView>> {
    CURRENT.lock().ok().and_then(|c| c.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_ids_map_to_recitation_words() {
        let view = ReciteView {
            ayah_base: ReciteView::ayah_base([7u32, 286].into_iter()),
            ..Default::default()
        };
        assert_eq!(view.page_word(1, 1, 1, "بِسْمِ"), word(0));
        assert_eq!(
            view.page_word(5, 1, 1, "\u{6dd}١"),
            Some(PageWord::Marker(3))
        );
        assert_eq!(view.page_word(6, 1, 2, "ٱلْحَمْدُ"), word(4));
        // 2:1 (الٓمٓ) comes after Al-Fatiha's 29 words and 7 ornaments.
        assert_eq!(view.page_word(37, 2, 1, "الٓمٓ"), word(29));
    }

    fn word(i: usize) -> Option<PageWord> {
        Some(PageWord::Word { first: i, last: i })
    }

    /// Source ids from the digital-khatt pages, engine indices from ref-v2.
    #[test]
    fn words_after_the_joined_word_in_37_130_line_up() {
        const VERSES: [u32; 114] = [
            7, 286, 200, 176, 120, 165, 206, 75, 129, 109, 123, 111, 43, 52, 99, 128, 111, 110, 98,
            135, 112, 78, 118, 64, 77, 227, 93, 88, 69, 60, 34, 30, 73, 54, 45, 83, 182, 88, 75,
            85, 54, 53, 89, 59, 37, 35, 38, 29, 18, 45, 60, 49, 62, 55, 78, 96, 29, 22, 24, 13, 14,
            11, 11, 18, 12, 12, 30, 52, 52, 44, 28, 28, 20, 56, 40, 31, 50, 40, 46, 42, 29, 19, 36,
            25, 22, 17, 19, 26, 30, 20, 15, 21, 11, 8, 8, 19, 5, 8, 8, 11, 11, 8, 3, 9, 5, 4, 7, 3,
            6, 3, 5, 4, 5, 6,
        ];
        let view = ReciteView {
            ayah_base: ReciteView::ayah_base(VERSES.into_iter()),
            current: Some(58041),
            ..Default::default()
        };
        // سَلَٰمٌ عَلَىٰٓ إِلْ يَاسِينَ ۝: the last mushaf word is engine words 58040 and 58041.
        assert_eq!(view.page_word(61957, 37, 130, "عَلَىٰٓ"), word(58039));
        let joined = view.page_word(61958, 37, 130, "إِلْ يَاسِينَ").unwrap();
        assert_eq!(
            joined,
            PageWord::Word {
                first: 58040,
                last: 58041
            }
        );
        assert!(view.is_current(joined));
        assert_eq!(
            view.page_word(61959, 37, 130, "\u{6dd}١٣٠"),
            Some(PageWord::Marker(58041))
        );
        // The next ayah starts on engine word 58042 (إِنَّا), not 58041.
        assert_eq!(view.page_word(61960, 37, 131, "إِنَّا"), word(58042));
        assert_eq!(view.page_word(61961, 37, 131, "كَذَٰلِكَ"), word(58043));
        // The last word of the Quran is the last engine word.
        assert_eq!(view.page_word(83667, 114, 6, "وَٱلنَّاسِ"), word(77432));
    }

    #[test]
    fn a_joined_word_stays_hidden_until_both_halves_are_recited() {
        let joined = PageWord::Word {
            first: 10,
            last: 11,
        };
        let mut view = ReciteView {
            start: 0,
            end: 20,
            revealed: 11,
            hide: true,
            ..Default::default()
        };
        assert!(view.is_hidden(joined));
        view.revealed = 12;
        assert!(!view.is_hidden(joined));
        view.marks.insert(11, Mark::Wrong);
        assert_eq!(view.mark(joined), Some(Mark::Wrong));
    }

    #[test]
    fn only_unrecited_session_words_are_hidden() {
        let view = ReciteView {
            start: 4,
            end: 29,
            revealed: 6,
            hide: true,
            ..Default::default()
        };
        let word = |i| PageWord::Word { first: i, last: i };
        assert!(!view.is_hidden(word(3)));
        assert!(!view.is_hidden(word(5)));
        assert!(view.is_hidden(word(6)));
        assert!(view.is_hidden(PageWord::Marker(7)));
        assert!(!view.is_hidden(word(29)));
    }
}
