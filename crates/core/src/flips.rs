//! Meaning flips: Whisper, unsure of a short Hindi word, writes a near-sound
//! that reverses the sentence (नहीं heard as ने). On the clip that showed it the
//! flipped token had p 0.57; beam search and prompt edits fixed it only by
//! breaking other clips. So the app watches a few words and listens to an unsure
//! one again. These are the pure parts: no model, no OS.
use crate::swaps::is_boundary;
use std::ops::Range;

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
    watch("थी", &["thi"], &["था", "थे"]),
    watch("थे", &["the"], &["था", "थी"]),
];

/// The entry for a Devanagari word, or for a Roman form in any case.
pub fn watch_entry(word: &str) -> Option<&'static Watch> {
    WATCH.iter().find(|w| w.word == word || w.roman.iter().any(|r| r.eq_ignore_ascii_case(word)))
}

// Calibration knobs, tuned against the clip gate (tests/flips_bench.rs).
pub const UNSURE_BELOW: f32 = 0.75;
pub const MAX_RECHECKS: usize = 2;
pub const PAD_S: f32 = 1.5;
pub const RECHECK_MIN_S: f32 = 10.0;
pub const ALIGN_S: f32 = 1.0;

/// `UNSURE_BELOW`, unless VOOZI_UNSURE_BELOW overrides it for a hand check.
pub fn unsure_below() -> f32 {
    std::env::var("VOOZI_UNSURE_BELOW").ok().and_then(|v| v.parse().ok()).unwrap_or(UNSURE_BELOW)
}

/// One Whisper token. Times are in centiseconds, as whisper.cpp gives them.
#[derive(Debug, Clone)]
pub struct Tok {
    pub bytes: Vec<u8>,
    pub p: f32,
    pub t0: i64,
    pub t1: i64,
}

/// One spoken word. Times are in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub p: f32,
    pub t0: f32,
    pub t1: f32,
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
            Some(Word { text: text.into(), p, t0: group[0].t0 as f32 / 100.0, t1: group.last()?.t1 as f32 / 100.0 })
        })
        .collect()
}

/// Indices of the words worth a second listen, least certain first.
pub fn unsure(words: &[Word], threshold: f32) -> Vec<usize> {
    let mut found: Vec<usize> = (0..words.len())
        .filter(|&i| {
            let w = &words[i];
            w.p < threshold && watch_entry(&w.text).is_some_and(|e| e.word == w.text && !e.partners.is_empty())
        })
        .collect();
    found.sort_by(|&a, &b| words[a].p.total_cmp(&words[b].p));
    found.truncate(MAX_RECHECKS);
    found
}

/// The stretch to listen to again, in seconds, clamped to the recording.
pub fn window(t0: f32, t1: f32, total_s: f32) -> (f32, f32) {
    ((t0 - PAD_S).max(0.0), (t1 + PAD_S).min(total_s))
}

/// `w` as indices into 16 kHz samples; never out of bounds or inverted.
pub fn sample_range(w: (f32, f32), n_samples: usize) -> Range<usize> {
    let at = |s: f32| ((s * 16_000.0) as usize).min(n_samples);
    at(w.0)..at(w.1).max(at(w.0))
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
