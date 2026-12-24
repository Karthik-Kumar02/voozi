//! Cleanup pipeline: layer 1 hints to the model, then layer 2 exact swaps.
//! Any provider failure falls back to the raw transcript (spec s6).
use crate::dictionary::Dictionary;
use crate::prompt::{strip_transcript_tags, system_prompt, user_message, without_transcript_tags};
use crate::providers::{CleanupProvider, OllamaProvider, Skip};
use crate::settings::{Language, Punctuation};
use crate::swaps::{apply_heard_swaps, apply_swaps};
use std::collections::HashSet;
use std::time::Duration;

const WORDS_PER_STEP: usize = 150;

/// Long dictations get proportionally more time: one base timeout per 150 words.
pub fn timeout_for(base: Duration, text: &str) -> Duration {
    let words = text.split_whitespace().count();
    base * words.div_ceil(WORDS_PER_STEP).max(1) as u32
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cleaned {
    pub text: String,
    /// Why the model's output was not used; None when it was.
    pub skipped: Option<Skip>,
    pub used_words: Vec<String>,
}

pub async fn clean(
    raw: &str,
    dict: &Dictionary,
    lang: Language,
    profile: Punctuation,
    provider: &dyn CleanupProvider,
) -> Cleaned {
    // Fix heard-as forms before the model too: it transliterates Devanagari
    // forms ("रिया" to "Rhea") so the post-cleanup pass alone would never see
    // them. Snippets expand only afterward, so they never reach a provider.
    let (pre, mut used_words) = apply_heard_swaps(raw.trim(), dict);
    let system = system_prompt(lang, &dict.hints(200), profile);
    let limit = timeout_for(provider.base_timeout(), &pre);
    let (model, skipped) = match tokio::time::timeout(limit, provider.clean(&system, &user_message(&pre))).await {
        Ok(Ok(s)) => match strip_transcript_tags(&s) {
            "" => (None, Some(Skip::EngineError)),
            t if looks_like_reply(&without_transcript_tags(&pre), t) => (None, Some(Skip::Replied)),
            t => (Some(finish_punctuation(t, &pre, profile)), None),
        },
        Ok(Err(e)) => (None, Some(e.downcast_ref::<Skip>().copied().unwrap_or(Skip::EngineError))),
        Err(_) => (None, Some(Skip::TooSlow)),
    };
    let (text, post_used) = apply_swaps(model.as_deref().unwrap_or(&pre), dict);
    for w in post_used {
        if !used_words.contains(&w) {
            used_words.push(w);
        }
    }
    Cleaned { text: text.trim().to_string(), skipped, used_words }
}

/// Reply guard knobs: overlap is judged only from this many Latin words, at this share of the
/// raw transcript, and a reply keeps less than or adds more than these shares.
const REPLY_MIN_WORDS: usize = 4;
const REPLY_MIN_LATIN: f32 = 0.6;
const REPLY_MIN_KEPT: f32 = 0.5;
const REPLY_MAX_NEW: f32 = 0.5;
/// A speaker who threw words away keeps few of them, but the cleanup still brings at most this share of its own.
const CORRECTED_MAX_NEW: f32 = 0.2;
const CORRECTION_CUES: &[&str] =
    &["scrap that", "scratch that", "forget that", "never mind", "no wait", "wait no", "no actually", "actually no", "i meant"];
/// Words cleanup may rightly write as numerals.
const NUMBER_WORDS: &[&str] = &[
    "zero", "oh", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty",
    "fifty", "sixty", "seventy", "eighty", "ninety", "hundred", "thousand", "lakh", "crore", "million", "billion",
    "double", "triple", "point",
];
/// Words cleanup may rightly remove, self-corrections included.
const FILLERS: &[&str] =
    &["um", "umm", "uh", "uhh", "hmm", "er", "erm", "ah", "like", "basically", "actually", "so", "no", "wait", "sorry", "mean"];
/// Assistant openers, each with the word that shows the speaker really said it.
const OPENERS: &[(&str, &str)] = &[
    ("please provide", "provide"),
    ("please share", "share"),
    ("please paste", "paste"),
    ("could you provide", "provide"),
    ("could you share", "share"),
    ("can you provide", "provide"),
    ("can you share", "share"),
    ("sure", "sure"),
    ("certainly", "certainly"),
    ("of course", "course"),
    ("absolutely", "absolutely"),
    ("here is", "here"),
    ("here are", "here"),
    ("i'm sorry", "sorry"),
    ("i am sorry", "sorry"),
    ("i'd be happy", "happy"),
    ("i would be happy", "happy"),
    ("happy to help", "happy"),
    ("as an ai", "ai"),
    ("great question", "question"),
    ("i think", "think"),
    ("in my opinion", "opinion"),
    ("thanks for sharing", "sharing"),
    ("thank you for sharing", "sharing"),
    ("got it", "got"),
];

/// The lowercased words written in Latin script, and how many words there are in any script.
/// Anything but a letter, digit or apostrophe ends a word ("ravi@example.com" is three), and
/// "here's" counts as "here is".
fn latin_words(s: &str) -> (Vec<String>, usize) {
    let s = s.replace('\u{2019}', "'").to_lowercase();
    // Devanagari signs such as the virama are not alphanumeric: the block stays whole, dandas aside.
    let breaks = |c: char| {
        !(c.is_alphanumeric() || c == '\'' || matches!(c, '\u{0900}'..='\u{0963}' | '\u{0966}'..='\u{097F}' | '\u{200C}' | '\u{200D}'))
    };
    let words: Vec<&str> = s
        .split(breaks)
        .filter(|w| !w.is_empty())
        .flat_map(|w| if w == "here's" { vec!["here", "is"] } else { vec![w] })
        .collect();
    let latin = words.iter().filter(|w| w.chars().all(|c| c.is_ascii_alphanumeric() || c == '\'')).map(|w| w.to_string());
    (latin.collect(), words.len())
}

/// True when `out` reads as an answer to `raw` rather than a cleanup of it, so it is never pasted
/// (a small model once answered "just use it" with "Please provide the text").
// ponytail: word lists and overlap, not a classifier. Roman Hinglish that cleanup respells and
// Devanagari-heavy raws are the ceiling: only the opener and length rules work there. Upgrade path:
// transliterate per script before comparing.
pub fn looks_like_reply(raw: &str, out: &str) -> bool {
    let (said, total) = latin_words(raw);
    let (got, _) = latin_words(out);
    // Devanagari-heavy speech comes back respelled, so its words say nothing about the output's.
    let latin = said.len() as f32 >= REPLY_MIN_LATIN * total as f32;
    let joined = got.join(" ");
    let opens = |o: &str| joined.strip_prefix(o).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    if latin && OPENERS.iter().any(|(opener, key)| opens(opener) && !said.iter().any(|w| w == key)) {
        return true;
    }
    if latin && said.len() >= REPLY_MIN_WORDS {
        let said_set: HashSet<&str> = said.iter().map(String::as_str).collect();
        let got_set: HashSet<&str> = got.iter().map(String::as_str).collect();
        // Numbers said in words come back as numerals: neither spelling counts against the other.
        let numeral = |w: &str| w.chars().any(|c| c.is_ascii_digit());
        let spoke_numbers = said.iter().any(|w| NUMBER_WORDS.contains(&w.as_str()));
        let wrote_numbers = got.iter().any(|w| numeral(w));
        let new = got.iter().filter(|w| !said_set.contains(w.as_str()) && !(spoke_numbers && numeral(w))).count() as f32;
        let meant: Vec<&str> = said_set
            .iter()
            .copied()
            .filter(|w| !FILLERS.contains(w) && !(wrote_numbers && NUMBER_WORDS.contains(w)))
            .collect();
        let kept = meant.iter().filter(|w| got_set.contains(**w)).count();
        let spoken = format!(" {} ", said.join(" "));
        let corrected = new <= CORRECTED_MAX_NEW * got.len() as f32
            && CORRECTION_CUES.iter().any(|cue| spoken.contains(&format!(" {cue} ")));
        if !corrected && !meant.is_empty() && (kept as f32) < REPLY_MIN_KEPT * meant.len() as f32 {
            return true;
        }
        if got.len() >= REPLY_MIN_WORDS && new > REPLY_MAX_NEW * got.len() as f32 {
            return true;
        }
    }
    out.split_whitespace().count() > 2 * raw.split_whitespace().count() + 8
}

/// Load the local model so the first dictation is fast.
pub async fn warm_up(p: &OllamaProvider) -> anyhow::Result<()> {
    p.chat("Reply with OK.", "OK", -1).await.map(|_| ())
}

/// Release the local model's memory when the app quits.
pub async fn unload(p: &OllamaProvider) -> anyhow::Result<()> {
    p.chat("", "", 0).await.map(|_| ())
}

const QUESTION_WORDS_HI: &[&str] = &[
    "kya", "kyun", "kyon", "kyu", "kaise", "kab", "kahan", "kahaan", "kaun", "kitna", "kitni", "kitne", "क्या", "क्यों",
    "कैसे", "कब", "कहाँ", "कहां", "कौन", "कितना",
];
const QUESTION_WORDS_EN: &[&str] = &["what", "why", "how", "when", "where", "who", "which", "whose"];
const AUXILIARIES: &[&str] =
    &["can", "could", "would", "will", "should", "shall", "may", "do", "does", "did", "is", "are", "was", "were", "have", "has"];
const SUBJECTS: &[&str] = &["i", "you", "we", "they", "he", "she", "it", "this", "that", "there"];

fn is_end_mark(c: char) -> bool {
    matches!(c, '.' | '?' | '!' | '।')
}

/// Upper-cases the first letter unless the word is lower camel case ("iPhone").
fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(first), second) if first.is_lowercase() && !second.is_some_and(char::is_uppercase) => {
            first.to_uppercase().chain(s[first.len_utf8()..].chars()).collect()
        }
        _ => s.to_string(),
    }
}

/// The E2B models often drop the final punctuation (spec risk Q1). Ends the last sentence with
/// `?` for clear question forms, else `.` (`।` after Devanagari), and capitalizes its first letter.
/// Text already ending in `.`, `?`, `!` or `।` (closing quotes and brackets aside) is returned as is.
pub fn finish_sentence(text: &str) -> String {
    let t = text.trim_end();
    let Some(last) = t.trim_end_matches(['"', '\'', '”', '’', ')', ']']).chars().last() else { return text.to_string() };
    if is_end_mark(last) {
        return text.to_string();
    }
    let start = t
        .char_indices()
        .filter(|&(i, c)| is_end_mark(c) && t[i + c.len_utf8()..].starts_with(char::is_whitespace))
        .map(|(i, c)| i + c.len_utf8())
        .next_back()
        .unwrap_or(0);
    let (head, tail) = t.split_at(start);
    let sentence = tail.trim_start();
    let words: Vec<String> = sentence
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| c.is_ascii_punctuation()).to_lowercase())
        .collect();
    let has = |list: &[&str], w: Option<&String>| w.is_some_and(|w| list.contains(&w.as_str()));
    // ponytail: word lists, not a parser. Hinglish puts the question word anywhere ("biryani kaise
    // banate hain"), so "pata nahi kab aayega" also gets `?`; English needs it first and not
    // followed by a subject ("when you get a chance ..." is a statement).
    let question = words.iter().any(|w| has(QUESTION_WORDS_HI, Some(w)))
        || (has(QUESTION_WORDS_EN, words.first()) && !sentence.contains(',') && !has(SUBJECTS, words.get(1)))
        || (has(AUXILIARIES, words.first()) && has(SUBJECTS, words.get(1)));
    let mark = if question {
        '?'
    } else if ('\u{0900}'..='\u{097F}').contains(&last) {
        '।'
    } else {
        '.'
    };
    format!("{}{}{}{mark}", capitalize(head), &tail[..tail.len() - sentence.len()], capitalize(sentence))
}

/// `finish_sentence` for a cleanup of `raw`: when Whisper heard a question (`raw` ends in `?`)
/// and the model dropped the mark, the sentence ends in `?` whatever the word lists say.
pub fn finish_sentence_from(text: &str, raw: &str) -> String {
    let out = finish_sentence(text);
    let asked = raw.trim_end().trim_end_matches(['"', '\'', '”', '’', ')', ']']).ends_with('?');
    match out.strip_suffix(['.', '।']) {
        Some(head) if asked && out != text => format!("{head}?"),
        _ => out,
    }
}

/// A spaced dash that joins a range. An em dash between bare numbers is a break in the sentence
/// ("I have 3, 2 are broken"), so only a unit before it makes that one a range.
fn joins_range(before: &str, dash: char, after: &str) -> bool {
    let numeric = |w: &str| w.chars().any(|c| c.is_ascii_digit());
    let mut left = before.rsplit('\n').next().unwrap_or_default().split_whitespace().rev();
    let last = left.next().unwrap_or_default().to_lowercase();
    let next = after.split('\n').next().unwrap_or_default().split_whitespace().next().unwrap_or_default();
    let clock = matches!(last.as_str(), "am" | "pm" | "a.m." | "p.m.") && left.next().is_some_and(numeric);
    let unit = clock
        || numeric(&last) && (last.contains(['%', '$', '\u{20ac}', '\u{a3}', '\u{20b9}']) || last.ends_with("am") || last.ends_with("pm"));
    numeric(next) && (unit || dash == '\u{2013}' && numeric(&last))
}

/// Em and en dashes out: a hyphen for a range or a minus, a dash bullet stays one, and elsewhere
/// nothing at either end of a line, a space after another mark, else a comma.
fn drop_dashes(text: &str) -> String {
    const BLANK: [char; 2] = [' ', '\t'];
    let list = text.trim().contains('\n');
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(['\u{2014}', '\u{2013}']) {
        out.push_str(&rest[..i]);
        let mut chars = rest[i..].chars();
        let dash = chars.next().unwrap_or_default();
        let after = chars.as_str();
        rest = after.trim_start_matches(BLANK);
        let left = out.trim_end_matches(BLANK);
        let (spaced_before, spaced_after) = (left.len() < out.len(), rest.len() < after.len());
        let (a, b) = (left.chars().next_back(), rest.chars().next());
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let line_start = left.is_empty() || left.ends_with('\n');
        if !spaced_before && !spaced_after && (digit(a) || digit(b)) {
            out.push('-');
        } else if joins_range(left, dash, rest) {
            out.truncate(left.len());
            out.push('-');
        } else if digit(b) && !spaced_after && (spaced_before || line_start) {
            // A minus sign keeps the space before it.
            out.push('-');
        } else {
            out.truncate(left.len());
            let line_end = rest.is_empty() || rest.starts_with(['\r', '\n']);
            match a {
                _ if line_end => {}
                _ if line_start => out.push_str(if list { "- " } else { "" }),
                Some(',' | ';' | ':' | '.' | '!' | '?') => out.push(' '),
                _ => out.push_str(", "),
            }
        }
    }
    out + rest
}

/// The shared safety step on a model reply: no dashes, an end mark, a capital first letter and,
/// under Casual, no full stop after a lone sentence.
pub fn finish_punctuation(text: &str, raw: &str, profile: Punctuation) -> String {
    let out = capitalize(&finish_sentence_from(&drop_dashes(text), raw));
    if profile == Punctuation::Casual && let Some(head) = out.trim_end().strip_suffix(['.', '।']) {
        let one_sentence = !head.chars().zip(head.chars().skip(1)).any(|(c, next)| is_end_mark(c) && next.is_whitespace());
        // A dot inside the last word means an abbreviation ("p.m.") or an ellipsis: keep it.
        if one_sentence && !head.split_whitespace().next_back().is_some_and(|w| w.contains('.')) {
            return head.to_string();
        }
    }
    out
}
