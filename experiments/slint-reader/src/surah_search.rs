//! Forgiving surah-name search for the reader: "nahl", "al nahl", "an-nahl",
//! "annahl" and "سورة النحل" all find An-Nahl. The shared data module keeps
//! its exact matching; the reader adds these matches on top of it.
use crate::data::{Resources, Result, SearchHit, Surah, normalize};

/// Definite articles as transliterations write them, after `loose_words`
/// (which spells "el" as "il" and folds "ash-sh" to "ash").
const LATIN_ARTICLES: [&str; 12] = [
    "al", "an", "ar", "as", "ash", "at", "ath", "ad", "adh", "az", "il", "ul",
];

/// Surahs for the surah list: the shared exact matches plus forgiving ones.
/// A number still means that surah alone.
pub fn browse_surahs(resources: &mut Resources, query: &str) -> Result<Vec<SearchHit>> {
    let loose = loose_ids(resources, query);
    if loose.is_empty() {
        return resources.browse_surahs(query);
    }
    let exact = resources.browse_surahs(query)?;
    surah_starts(resources, &exact, &loose)
}

/// Search: a typed surah name lists its surahs; anything else (a page
/// number, verse words) searches as before.
pub fn browse_search(resources: &mut Resources, query: &str) -> Result<Vec<SearchHit>> {
    let hits = resources.browse_search(query)?;
    let loose = loose_ids(resources, query);
    if loose.is_empty()
        || hits
            .first()
            .is_some_and(|hit| matches!(hit.kind, crate::data::SearchKind::Page))
    {
        return if hits.len() >= SHARED_TEXT_LIMIT
            && hits
                .iter()
                .all(|hit| matches!(hit.kind, crate::data::SearchKind::Ayah))
        {
            all_text_hits(resources, query)
        } else {
            Ok(hits)
        };
    }
    let exact: Vec<SearchHit> = hits
        .into_iter()
        .filter(|hit| matches!(hit.kind, crate::data::SearchKind::Surah))
        .collect();
    surah_starts(resources, &exact, &loose)
}

/// The shared text search stops after this many ayahs.
const SHARED_TEXT_LIMIT: usize = 80;

/// Every ayah a text search matches, in Quran order, for "Show more". Matching
/// is the shared search's own (normalized and expanded text), so the first 80
/// are the ones it returns.
fn all_text_hits(resources: &mut Resources, query: &str) -> Result<Vec<SearchHit>> {
    let query = normalize(query);
    Ok(resources
        .index()?
        .iter()
        .filter(|hit| hit.normalized_text.contains(&query) || hit.expanded_text.contains(&query))
        .cloned()
        .collect())
}

/// The surahs a name typed loosely finds. Numbers are left to the shared search.
fn loose_ids(resources: &Resources, query: &str) -> Vec<u32> {
    if query.trim().is_empty() || query.len() > 2048 || query.trim().parse::<u32>().is_ok() {
        return Vec::new();
    }
    let keys = surah_loose_query(query);
    if keys.is_empty() {
        return Vec::new();
    }
    resources
        .surahs
        .iter()
        .filter(|surah| surah_loose_matches(&surah_loose_forms(surah), &keys))
        .map(|surah| surah.id)
        .collect()
}

/// The start of every surah found exactly or loosely, in surah order.
fn surah_starts(
    resources: &mut Resources,
    exact: &[SearchHit],
    loose: &[u32],
) -> Result<Vec<SearchHit>> {
    Ok(resources
        .browse_surahs("")?
        .into_iter()
        .filter(|hit| loose.contains(&hit.surah) || exact.iter().any(|e| e.surah == hit.surah))
        .collect())
}

/// Words for forgiving surah-name matching: case, marks, apostrophes, hyphens,
/// "ee"/"i", "oo"/"u", doubled letters and ة/ه no longer matter.
fn loose_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    for c in normalize(text).chars() {
        let c = match c {
            'e' => 'i',
            'o' => 'u',
            'ة' => 'ه',
            _ => c,
        };
        if matches!(
            c,
            '\'' | '\u{2018}' | '\u{2019}' | '`' | '\u{00B4}' | '\u{02BB}'..='\u{02BF}'
        ) {
            continue;
        }
        if c.is_alphanumeric() {
            if !word.ends_with(c) || is_arabic_char(c) {
                word.push(c);
            }
        } else if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Joins words and folds the doubled letter an assimilated article leaves.
/// Arabic letters are never folded: الليل and اللهب spell two lams.
fn loose_join(words: &[String]) -> String {
    let mut key = String::new();
    for c in words.concat().chars() {
        if !key.ends_with(c) || is_arabic_char(c) {
            key.push(c);
        }
    }
    key
}

/// Removes an Arabic word's definite article: النحل -> نحل.
fn arabic_bare(word: &str) -> &str {
    word.strip_prefix("ال")
        .filter(|rest| rest.chars().count() >= 2)
        .unwrap_or(word)
}

fn is_arabic_char(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

fn is_arabic(word: &str) -> bool {
    word.chars().any(is_arabic_char)
}

/// Every spelling a surah name is found by: without its article, with "al" or
/// its own assimilated article, and from each later word (so "Imran" finds
/// Ali 'Imran). Arabic names are kept without articles.
fn surah_loose_forms(surah: &Surah) -> Vec<String> {
    let mut forms = Vec::new();
    let mut push = |form: String| {
        if !form.is_empty() && !forms.contains(&form) {
            forms.push(form);
        }
    };
    let latin = loose_words(&surah.name_simple);
    let (article, bare) = match latin.split_first() {
        Some((first, rest)) if !rest.is_empty() && LATIN_ARTICLES.contains(&first.as_str()) => {
            (Some(first.clone()), rest.to_vec())
        }
        _ => (None, latin.clone()),
    };
    for start in 0..bare.len() {
        push(loose_join(&bare[start..]));
    }
    if let Some(article) = article {
        // "an-nahl", "al-nahl", and "anahl" for an assimilated article typed
        // with one consonant ("adhariyat").
        let single = if article == "al" { None } else { Some("a") };
        for article in [Some(article.as_str()), Some("al"), single]
            .into_iter()
            .flatten()
        {
            let mut words = vec![article.to_owned()];
            words.extend(bare.iter().cloned());
            push(loose_join(&words));
        }
    }
    let arabic: Vec<String> = loose_words(&surah.name_arabic)
        .iter()
        .map(|w| arabic_bare(w).to_owned())
        .collect();
    for start in 0..arabic.len() {
        push(loose_join(&arabic[start..]));
    }
    forms
}

/// The forgiving keys of a typed surah name: as typed without separators, and
/// without a leading article. "Surah"/"سورة" before the name is ignored.
fn surah_loose_query(query: &str) -> Vec<String> {
    let mut words = loose_words(query);
    // "sourah"/"soorah" arrive here as "surah", "sureh" as "surih".
    if words.len() > 1 && ["surah", "sura", "surat", "surih", "سوره"].contains(&words[0].as_str())
    {
        words.remove(0);
    }
    let mut keys = if words.iter().any(|w| is_arabic(w)) {
        let bare: Vec<String> = words.iter().map(|w| arabic_bare(w).to_owned()).collect();
        vec![loose_join(&bare)]
    } else {
        vec![loose_join(&words)]
    };
    if words.len() > 1 && LATIN_ARTICLES.contains(&words[0].as_str()) {
        keys.push(loose_join(&words[1..]));
    }
    keys.retain(|k| !k.is_empty());
    keys
}

/// A name matches when one of its forms begins with one of the query's keys.
/// Matching from the start keeps Arabic verse words such as الحمد from
/// turning into a chapter jump (to محمد).
fn surah_loose_matches(forms: &[String], keys: &[String]) -> bool {
    keys.iter()
        .any(|key| forms.iter().any(|form| form.starts_with(key.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::SearchKind;
    use std::path::PathBuf;

    #[test]
    fn surah_names_are_found_however_they_are_typed() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public-qul");
        let mut r = Resources::open(root).unwrap();
        let found = |r: &mut Resources, query: &str| -> Vec<u32> {
            let ids: Vec<u32> = browse_surahs(r, query)
                .unwrap()
                .iter()
                .map(|h| h.surah)
                .collect();
            let browsed: Vec<u32> = browse_search(r, query)
                .unwrap()
                .iter()
                .filter(|h| h.kind == SearchKind::Surah)
                .map(|h| h.surah)
                .collect();
            assert_eq!(ids, browsed, "browse and search disagree on {query:?}");
            ids
        };
        let cases: &[(u32, &[&str])] = &[
            (
                16,
                &[
                    "nahl",
                    "Nahl",
                    "al nahl",
                    "an-nahl",
                    "an nahl",
                    "annahl",
                    "AN-NAHL",
                    "el nahl",
                    "surah an-nahl",
                    "سورة النحل",
                    "النحل",
                    "نحل",
                    "سوره النحل",
                ],
            ),
            (
                23,
                &[
                    "Al-Mu'minun",
                    "al muminun",
                    "al-mu’minoon",
                    "muminoon",
                    "almuminun",
                    "المؤمنون",
                    "مؤمنون",
                ],
            ),
            (
                49,
                &[
                    "Al-Hujurat",
                    "hujurat",
                    "al hujurat",
                    "alhujuraat",
                    "سورة الحجرات",
                    "حجرات",
                ],
            ),
            (
                26,
                &[
                    "Ash-Shu'ara",
                    "shuara",
                    "ash shuara",
                    "as-shu'araa",
                    "ashshuara",
                    "al shuara",
                    "الشعراء",
                    "سورة الشعراء",
                ],
            ),
            (
                36,
                &[
                    "Ya-Sin",
                    "yasin",
                    "ya sin",
                    "yaseen",
                    "Ya Seen",
                    "يس",
                    "سورة يس",
                ],
            ),
            (
                1,
                &[
                    "Al-Fatiha",
                    "al fatiha",
                    "fatihah",
                    "alfatiha",
                    "al-faatiha",
                    "fatiha",
                    "الفاتحة",
                    "فاتحه",
                    "سورة الفاتحة",
                ],
            ),
            (
                3,
                &[
                    "Ali 'Imran",
                    "al imran",
                    "aal imran",
                    "imran",
                    "آل عمران",
                    "عمران",
                ],
            ),
            (
                51,
                &[
                    "adh-dhariyat",
                    "adh dhariyat",
                    "ad dhariyat",
                    "adhariyat",
                    "dhariyat",
                    "الذاريات",
                ],
            ),
            (
                55,
                &[
                    "ar rahman",
                    "rahmaan",
                    "ar-rahmaan",
                    "arrahman",
                    "الرحمن",
                    "رحمن",
                ],
            ),
            (91, &["ash shams", "as shams", "ashshams", "shams", "الشمس"]),
            (92, &["al layl", "layl", "الليل", "ليل"]),
            (12, &["yusuf", "yousuf", "yoosuf"]),
            (14, &["ibraheem", "ibrahim", "إبراهيم"]),
        ];
        for (id, queries) in cases {
            for query in *queries {
                assert!(
                    found(&mut r, query).contains(id),
                    "{query:?} should find surah {id}"
                );
            }
        }
        // Typed in full, a name finds that surah alone.
        for query in [
            "an nahl",
            "annahl",
            "al-hujurat",
            "ash-shuara",
            "yaseen",
            "al fatiha",
        ] {
            assert_eq!(
                found(&mut r, query).len(),
                1,
                "{query:?} found more than one surah"
            );
        }
        // Every surah, written with and without its article, joined or spaced.
        for s in r.surahs.clone() {
            let lower = s.name_simple.to_lowercase();
            let bare = lower
                .split_once('-')
                .map_or(lower.as_str(), |(_, b)| b)
                .to_owned();
            let arabic_bare = s.name_arabic.strip_prefix("ال").unwrap_or(&s.name_arabic);
            for query in [
                lower.clone(),
                lower.replace('-', " "),
                lower.replace('-', ""),
                bare.clone(),
                format!("al {bare}"),
                format!("surah {lower}"),
                format!("سورة {}", s.name_arabic),
                arabic_bare.to_owned(),
            ] {
                assert!(
                    found(&mut r, &query).contains(&s.id),
                    "{query:?} should find surah {}",
                    s.id
                );
            }
        }
        // Numbers still mean a surah in the surah list and a page in search.
        let numbered: Vec<u32> = browse_surahs(&mut r, "16")
            .unwrap()
            .iter()
            .map(|h| h.surah)
            .collect();
        assert_eq!(numbered, vec![16]);
        assert_eq!(
            browse_search(&mut r, "16").unwrap()[0].kind,
            SearchKind::Page
        );
        // Verse words are searched, not turned into a chapter (الحمد is not محمد).
        let words = browse_search(&mut r, "الحمد").unwrap();
        assert!(!words.is_empty() && words.iter().all(|h| h.kind == SearchKind::Ayah));
    }

    #[test]
    fn text_search_returns_every_match_after_the_shared_first_80() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public-qul");
        let mut r = Resources::open(root).unwrap();
        let shared = r.search("الله").unwrap();
        assert_eq!(shared.len(), SHARED_TEXT_LIMIT);
        let all = browse_search(&mut r, "الله").unwrap();
        assert!(all.len() > 1000, "{} matches", all.len());
        assert!(all.iter().all(|h| h.kind == SearchKind::Ayah));
        let keys = |hits: &[SearchHit]| hits.iter().map(|h| h.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&all[..SHARED_TEXT_LIMIT]), keys(&shared));
        // Fewer matches than the limit, references and surah names are unchanged.
        assert_eq!(browse_search(&mut r, "2:255").unwrap().len(), 1);
        assert_eq!(
            browse_search(&mut r, "baqar").unwrap()[0].kind,
            SearchKind::Surah
        );
    }
}
