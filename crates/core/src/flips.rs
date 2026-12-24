//! Meaning flips: Whisper, unsure of a short Hindi word, writes a near-sound
//! that reverses the sentence (नहीं heard as ने). On the clip that showed it the
//! flipped token had p 0.57; beam search and prompt edits fixed it only by
//! breaking other clips, and listening to the spot again rarely found the word.
//! So the app watches a few words and, when unsure of one, offers its partner.
//! These are the pure parts: no model, no OS.
use crate::swaps::is_boundary;

pub struct Watch {
    /// Devanagari, as Whisper writes it.
    pub word: &'static str,
    /// Forms cleanup may write it as; the first is the one used in a fix.
    pub roman: &'static [&'static str],
    /// Near-sounds that change the meaning. Empty: counted, never asked about.
    pub partners: &'static [&'static str],
}

const fn watch(word: &'static str, roman: &'static [&'static str], partners: &'static [&'static str]) -> Watch {
    Watch { word, roman, partners }
}

pub const WATCH: &[Watch] = &[
    watch("नहीं", &["nahin", "nahi"], &["ने"]),
    watch("ने", &["ne"], &["नहीं"]),
    watch("ना", &["na"], &[]),
    watch("मत", &["mat"], &[]),
    watch("है", &["hai"], &["हैं"]),
    watch("हैं", &["hain"], &["है"]),
    watch("था", &["tha"], &["थी", "थे"]),
    watch("थी", &["thi", "thie"], &["था", "थे"]),
    watch("थे", &["the", "thhe"], &["था", "थी"]),
];

/// The entry for a Devanagari word, or for a Roman form in any case.
pub fn watch_entry(word: &str) -> Option<&'static Watch> {
    WATCH.iter().find(|w| w.word == word || w.roman.iter().any(|r| r.eq_ignore_ascii_case(word)))
}

/// Calibration knob: a watched word less certain than this is asked about.
pub const UNSURE_BELOW: f32 = 0.75;

/// `UNSURE_BELOW`, unless VOOZI_UNSURE_BELOW overrides it for a hand check.
pub fn unsure_below() -> f32 {
    std::env::var("VOOZI_UNSURE_BELOW").ok().and_then(|v| v.parse().ok()).unwrap_or(UNSURE_BELOW)
}

/// One Whisper token.
#[derive(Debug, Clone)]
pub struct Tok {
    pub bytes: Vec<u8>,
    pub p: f32,
}

/// One spoken word.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub p: f32,
}

/// Joins tokens into words: a leading space starts a new one. Bytes are joined
/// before decoding, so a character split across tokens comes out whole. `p` is
/// the lowest among the tokens that are not only punctuation.
pub fn words_from_tokens(toks: &[Tok]) -> Vec<Word> {
    toks.chunk_by(|_, next| !next.bytes.starts_with(b" "))
        .filter_map(|group| {
            let bytes: Vec<u8> = group.iter().flat_map(|t| t.bytes.iter().copied()).collect();
            let full = String::from_utf8_lossy(&bytes);
            let text = full.trim_matches(is_boundary);
            if text.is_empty() {
                return None;
            }
            let start = full.find(text)?;
            let end = start + text.len();
            let mut at = 0;
            let p = group
                .iter()
                .filter(|t| {
                    let from = at;
                    at += t.bytes.len();
                    from < end && at > start
                })
                .map(|t| t.p)
                .fold(1.0, f32::min);
            Some(Word { text: text.into(), p })
        })
        .collect()
}

/// A watched word Whisper was unsure of, to be offered for a swap.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// Devanagari, as Whisper wrote it.
    pub heard: String,
    /// The near-sound it may have been.
    pub meant: String,
    /// Which `heard` this is, counting from 0 among the same words of the transcript.
    pub nth: usize,
}

/// The least certain partnered watch word below `threshold`, if any. None when
/// `words` and `text` disagree on how often it occurs: `nth` would be a guess.
pub fn ask_for(text: &str, words: &[Word], threshold: f32) -> Option<Ask> {
    let (at, word, entry) = words
        .iter()
        .enumerate()
        .filter(|(_, w)| w.p < threshold)
        .filter_map(|(i, w)| Some((i, w, watch_entry(&w.text).filter(|e| e.word == w.text && !e.partners.is_empty())?)))
        .min_by(|a, b| a.1.p.total_cmp(&b.1.p))?;
    let same = |w: &&Word| w.text == word.text;
    (words.iter().filter(same).count() == count_words(text, &[entry.word])).then(|| Ask {
        heard: entry.word.into(),
        meant: entry.partners[0].into(),
        nth: words[..at].iter().filter(same).count(),
    })
}

/// Byte offset and core (edge punctuation stripped) of each word equal to one of `forms`.
fn matches<'a>(text: &'a str, forms: &'a [&str]) -> impl Iterator<Item = (usize, &'a str)> {
    text.split_whitespace()
        .map(|t| t.trim_matches(is_boundary))
        .filter(|core| forms.iter().any(|f| core.eq_ignore_ascii_case(f)))
        .map(|core| (core.as_ptr() as usize - text.as_ptr() as usize, core))
}

pub fn count_words(text: &str, forms: &[&str]) -> usize {
    matches(text, forms).count()
}

/// `text` with the `n`th (from 0) word matching `forms` replaced by `to`; every
/// other byte is kept. A capitalized match capitalizes a Roman `to`.
pub fn replace_nth_word(text: &str, forms: &[&str], n: usize, to: &str) -> Option<String> {
    let (at, core) = matches(text, forms).nth(n)?;
    let mut to = to.to_string();
    if core.starts_with(|c: char| c.is_ascii_uppercase()) && to.is_ascii() {
        to[..1].make_ascii_uppercase();
    }
    Some(format!("{}{to}{}", &text[..at], &text[at + core.len()..]))
}

/// The Swap for an `Ask`, found in the text that was pasted.
#[derive(Debug, Clone, PartialEq)]
pub struct Fix {
    /// As it stands in the pasted text, lowercased.
    pub heard: String,
    pub meant: String,
    /// The pasted text with that one word replaced.
    pub corrected: String,
}

/// Where `ask.heard` of the transcript `raw` ended up in `pasted`, in either
/// script. It overwrites the user's text later, so None unless the word is there
/// exactly as often as in `raw`, in one script only.
pub fn locate_fix(pasted: &str, raw: &str, ask: &Ask) -> Option<Fix> {
    let heard = watch_entry(&ask.heard)?;
    let meant = watch_entry(&ask.meant)?;
    let devanagari = [heard.word];
    let n = count_words(raw, &devanagari);
    let in_devanagari = count_words(pasted, &devanagari);
    let in_roman = count_words(pasted, heard.roman);
    let (forms, to): (&[&str], &str) = if in_devanagari == n && in_roman == 0 {
        (&devanagari, meant.word)
    // A Roman form in `raw` is an English word ("the", "mat"): it could be taken for this one.
    } else if in_roman == n && in_devanagari == 0 && count_words(raw, heard.roman) == 0 {
        (heard.roman, meant.roman[0])
    } else {
        return None;
    };
    let (_, found) = matches(pasted, forms).nth(ask.nth)?;
    Some(Fix { heard: found.to_lowercase(), meant: to.into(), corrected: replace_nth_word(pasted, forms, ask.nth, to)? })
}
