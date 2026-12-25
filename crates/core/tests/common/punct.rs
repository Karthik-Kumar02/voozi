//! Punctuation scoring, shared by the benchmark and the history check.
#![allow(dead_code)]
use std::collections::BTreeSet;
use voozi_core::settings::Punctuation;

const QUOTES: [char; 6] = ['"', '\'', '\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}'];
const END_MARKS: [char; 4] = ['.', '?', '!', '।'];

fn word(token: &str) -> String {
    token
        .trim_matches(|c: char| c.is_ascii_punctuation() || QUOTES.contains(&c) || c == '।')
        .to_lowercase()
        .replace('\u{2019}', "'")
}

pub fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(word).filter(|w| !w.is_empty()).collect()
}

/// A comma is identified by the words on both sides of it, so texts need no alignment.
pub fn comma_pairs(s: &str) -> BTreeSet<(String, String)> {
    let tokens: Vec<&str> = s.split_whitespace().filter(|t| !word(t).is_empty()).collect();
    tokens
        .windows(2)
        .filter(|w| w[0].trim_end_matches(|c| QUOTES.contains(&c)).ends_with(','))
        .map(|w| (word(w[0]), word(w[1])))
        .collect()
}

/// Word-level Levenshtein distance.
pub fn word_edits(a: &[String], b: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = (diagonal + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], cost);
        }
    }
    row[b.len()]
}

pub fn sentences(s: &str) -> Vec<&str> {
    let (mut out, mut start) = (Vec::new(), 0);
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if END_MARKS.contains(&c) && chars.peek().is_none_or(|(_, next)| next.is_whitespace()) {
            out.push(&s[start..i + c.len_utf8()]);
            start = i + c.len_utf8();
        }
    }
    if !s[start..].trim().is_empty() {
        out.push(&s[start..]);
    }
    out
}

/// Sentences with more than 20 words and no comma.
pub fn long_without_comma(s: &str) -> usize {
    sentences(s).into_iter().filter(|x| x.split_whitespace().count() > 20 && !x.contains(',')).count()
}

fn unquoted(s: &str) -> &str {
    s.trim_end().trim_end_matches(|c| QUOTES.contains(&c) || c == ')' || c == ']')
}

pub fn ends_ok(s: &str, p: Punctuation) -> bool {
    let t = unquoted(s);
    let marked = t.ends_with(END_MARKS);
    match p {
        // Casual leaves the full stop off a lone statement and keeps it when there are more.
        Punctuation::Casual => t.ends_with(['?', '!']) || marked == (sentences(t).len() > 1),
        _ => marked,
    }
}

pub fn has_dash(s: &str) -> bool {
    s.contains(['\u{2014}', '\u{2013}'])
}

/// Each pair is (hits, total).
#[derive(Default)]
pub struct Tally {
    pub kept: (u32, u32),
    pub dropped: (u32, u32),
    pub added: (u32, u32),
    pub long_missing: (u32, u32),
    pub grammar: (u32, u32),
    pub ends: (u32, u32),
    pub dashes: u32,
    pub skipped: u32,
    pub changed: Vec<f32>,
}

fn count(pair: &mut (u32, u32), hit: bool) {
    pair.0 += u32::from(hit);
    pair.1 += 1;
}

pub fn tally_case(t: &mut Tally, raw: &str, expected: &str, output: &str, tags: &[String], p: Punctuation) {
    let (spoken, wanted, got) = (comma_pairs(raw), comma_pairs(expected), comma_pairs(output));
    for pair in &spoken {
        if wanted.contains(pair) {
            count(&mut t.kept, got.contains(pair));
        } else {
            count(&mut t.dropped, !got.contains(pair));
        }
    }
    for pair in wanted.difference(&spoken) {
        count(&mut t.added, got.contains(pair));
    }
    let (out, exp) = (words(output), words(expected));
    if tags.iter().any(|x| x == "long") {
        count(&mut t.long_missing, long_without_comma(output) == 0);
    }
    if tags.iter().any(|x| x == "grammar") {
        count(&mut t.grammar, out == exp);
    }
    let asked = unquoted(expected).ends_with('?');
    count(&mut t.ends, ends_ok(output, p) && (!asked || unquoted(output).ends_with('?')));
    t.dashes += u32::from(has_dash(output));
    t.changed.push(word_edits(&out, &exp) as f32 / exp.len().max(1) as f32);
}
