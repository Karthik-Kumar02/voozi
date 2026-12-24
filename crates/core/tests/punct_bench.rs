//! Punctuation check: how close each cleanup profile's output is to the expected version of the
//! made-up transcripts in `fixtures/punct_cases.json` (commas, end marks, dashes, grammar, words).
//! BENCH_PROFILE=textbook|natural (default)|casual picks the expected version.
//! BENCH_BACKEND=ollama|openai, BENCH_URL, BENCH_MODEL, BENCH_TOKEN (openai only).
//! BENCH_PUNCT_FIX=1 applies `finish_sentence_from`, as `LocalEngine` does for the bundled model.
//! Run: cargo test --release -p voozi-core --test punct_bench -- --ignored --nocapture
mod common;
use async_trait::async_trait;
use common::punct::{Tally, comma_pairs, ends_ok, has_dash, long_without_comma, tally_case, word_edits, words};
use serde::Deserialize;
use std::time::{Duration, Instant};
use voozi_core::pipeline::{clean, finish_sentence_from};
use voozi_core::providers::{CleanupProvider, OllamaProvider, OpenAiProvider};
use voozi_core::settings::{Language, Punctuation};

// Bars, one column per profile (textbook, natural, casual); None is not checked.
// Calibration knobs: never loosen one to make a run pass.
const KEPT_MIN: [Option<f32>; 3] = [Some(0.9), Some(0.9), None];
const DROPPED_MIN: [Option<f32>; 3] = [Some(0.6), None, Some(0.5)];
const ADDED_MIN: [Option<f32>; 3] = [Some(0.7), Some(0.5), None];
const LONG_MISSING_MAX: [Option<f32>; 3] = [Some(0.1), Some(0.2), None];
const GRAMMAR_MIN: [Option<f32>; 3] = [Some(0.5), None, None];
const CHANGED_MEAN_MAX: f32 = 0.05;
const CHANGED_WORST_MAX: f32 = 0.20;

#[derive(Deserialize)]
struct Case {
    raw: String,
    textbook: String,
    natural: String,
    casual: String,
    #[serde(default)]
    tags: Vec<String>,
}

impl Case {
    fn expected(&self, p: Punctuation) -> &str {
        match p {
            Punctuation::Textbook => &self.textbook,
            Punctuation::Natural => &self.natural,
            Punctuation::Casual => &self.casual,
        }
    }

    /// Devanagari output (and so `।`) is only asked for under the Hindi language setting.
    fn language(&self) -> Language {
        if self.tags.iter().any(|t| t == "devanagari") { Language::Hindi } else { Language::Auto }
    }
}

const PROFILES: [(&str, Punctuation); 3] =
    [("textbook", Punctuation::Textbook), ("natural", Punctuation::Natural), ("casual", Punctuation::Casual)];

fn profile() -> (&'static str, Punctuation) {
    let name = std::env::var("BENCH_PROFILE").unwrap_or_else(|_| "natural".into());
    *PROFILES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("unknown BENCH_PROFILE {name}"))
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("fixtures/punct_cases.json")).unwrap()
}

/// Names of the bars `t` misses under `p`. A bar with nothing to count passes.
fn missed_bars(t: &Tally, p: Punctuation) -> Vec<&'static str> {
    let i = p as usize;
    let share = |(hits, total): (u32, u32)| (total > 0).then(|| hits as f32 / total as f32);
    let under = |pair, min: Option<f32>| matches!((share(pair), min), (Some(s), Some(m)) if s < m);
    let long = (t.long_missing.1 - t.long_missing.0, t.long_missing.1);
    let mean = t.changed.iter().sum::<f32>() / t.changed.len().max(1) as f32;
    let worst = t.changed.iter().copied().fold(0.0, f32::max);
    [
        ("skipped", t.skipped > 0),
        ("dashes", t.dashes > 0),
        ("ends", t.ends.0 < t.ends.1),
        ("kept", under(t.kept, KEPT_MIN[i])),
        ("dropped", under(t.dropped, DROPPED_MIN[i])),
        ("added", under(t.added, ADDED_MIN[i])),
        ("long_missing", matches!((share(long), LONG_MISSING_MAX[i]), (Some(s), Some(m)) if s > m)),
        ("grammar", under(t.grammar, GRAMMAR_MIN[i])),
        ("changed_mean", mean > CHANGED_MEAN_MAX),
        ("changed_max", worst > CHANGED_WORST_MAX),
    ]
    .into_iter()
    .filter_map(|(name, missed)| missed.then_some(name))
    .collect()
}

struct Punctuated(Box<dyn CleanupProvider>);

#[async_trait]
impl CleanupProvider for Punctuated {
    fn base_timeout(&self) -> Duration {
        self.0.base_timeout()
    }
    async fn clean(&self, system: &str, text: &str) -> anyhow::Result<String> {
        self.0.clean(system, text).await.map(|t| finish_sentence_from(&t, text))
    }
}

fn provider() -> Box<dyn CleanupProvider> {
    let p = backend();
    if std::env::var("BENCH_PUNCT_FIX").is_ok_and(|v| v == "1") { Box::new(Punctuated(p)) } else { p }
}

fn backend() -> Box<dyn CleanupProvider> {
    let env = |k: &str| std::env::var(k).ok();
    match env("BENCH_BACKEND").as_deref() {
        Some("openai") => Box::new(OpenAiProvider {
            base_url: env("BENCH_URL").expect("BENCH_URL"),
            token: env("BENCH_TOKEN").unwrap_or_default(),
            model: env("BENCH_MODEL").expect("BENCH_MODEL"),
        }),
        None | Some("ollama") => {
            let d = OllamaProvider::default();
            Box::new(OllamaProvider {
                base_url: env("BENCH_URL").unwrap_or(d.base_url),
                model: env("BENCH_MODEL").unwrap_or(d.model),
            })
        }
        Some(b) => panic!("unknown BENCH_BACKEND {b}"),
    }
}

#[test]
fn comma_pairs_ignore_case_and_marks() {
    let p = comma_pairs("Hello, how are you? Well, fine.");
    assert!(p.contains(&("hello".into(), "how".into())) && p.contains(&("well".into(), "fine".into())));
    assert_eq!(p.len(), 2);
}

#[test]
fn tally_counts_kept_dropped_added() {
    let mut t = Tally::default();
    let raw = "so, the team, wants it today and we can ship it";
    let exp = "So the team wants it today, and we can ship it.";
    tally_case(&mut t, raw, exp, "So the team, wants it today, and we can ship it.", &[], Punctuation::Textbook);
    assert_eq!(t.kept, (0, 0));
    assert_eq!(t.dropped, (1, 2)); // "so," dropped, "team," kept by mistake
    assert_eq!(t.added, (1, 1));
    assert_eq!(t.ends, (1, 1));
}

#[test]
fn a_question_must_end_with_a_question_mark() {
    let mut t = Tally::default();
    tally_case(&mut t, "are you coming", "Are you coming?", "Are you coming", &[], Punctuation::Casual);
    assert_eq!(t.ends, (0, 1));
}

#[test]
fn long_sentences_and_endings() {
    let long = "we should move the review to thursday because half the team is travelling on wednesday and nobody has read the draft yet.";
    assert_eq!(long_without_comma(long), 1);
    assert_eq!(long_without_comma("Short one. Another short one."), 0);
    assert!(ends_ok("See you at 5", Punctuation::Casual) && !ends_ok("See you at 5", Punctuation::Natural));
    assert!(ends_ok("Done. See you.", Punctuation::Casual) && ends_ok("Coming?", Punctuation::Casual));
    assert!(!ends_ok("See you at 5.", Punctuation::Casual) && !ends_ok("Done. See you", Punctuation::Casual));
    assert!(has_dash("a \u{2014} b") && !has_dash("10-20"));
}

#[test]
fn word_edits_counts_words() {
    let w = |s: &str| words(s);
    assert_eq!(word_edits(&w("the team want it"), &w("The team wants it.")), 1);
    assert_eq!(word_edits(&w(""), &w("a b")), 2);
}

#[test]
fn bars_apply_per_profile() {
    let t = Tally { kept: (1, 2), long_missing: (4, 6), ..Tally::default() };
    assert_eq!(missed_bars(&t, Punctuation::Textbook), ["kept", "long_missing"]);
    assert_eq!(missed_bars(&t, Punctuation::Casual), Vec::<&str>::new());
}

#[test]
fn fixtures_parse_and_are_made_up_text() {
    let cases = cases();
    assert!(!cases.is_empty());
    for c in &cases {
        for s in [&c.textbook, &c.natural, &c.casual] {
            assert!(!has_dash(s), "expected text has a dash: {s}");
        }
    }
}

#[test]
fn fixtures_cover_every_tag() {
    let cases = cases();
    assert_eq!(cases.len(), 30);
    for (tag, min) in [
        ("long", 6),
        ("wrong_comma", 6),
        ("kept_comma", 6),
        ("grammar", 5),
        ("question", 4),
        ("list", 3),
        ("hinglish", 5),
        ("one_sentence", 4),
        ("dash", 2),
        ("devanagari", 1),
    ] {
        let n = cases.iter().filter(|c| c.tags.iter().any(|t| t == tag)).count();
        assert!(n >= min, "{tag}: {n} of {min}");
    }
}

/// The profiles differ in punctuation only (Textbook also fixes grammar), and no version adds words.
#[test]
fn fixtures_are_consistent_across_profiles() {
    for c in cases() {
        let has = |tag: &str| c.tags.iter().any(|t| t == tag);
        let natural = words(&c.natural);
        assert_eq!(natural, words(&c.casual), "{}", c.raw);
        assert_eq!(words(&c.textbook) == natural, !has("grammar"), "{}", c.raw);
        let mut spoken = words(&c.raw.replace(['\u{2014}', '\u{2013}'], "-")).into_iter();
        assert!(natural.iter().all(|w| spoken.any(|s| s == *w)), "words not in the raw: {}", c.raw);
        assert!(comma_pairs(&c.casual).is_subset(&comma_pairs(&c.natural)), "{}", c.raw);
        assert_eq!(has_dash(&c.raw), has("dash"), "{}", c.raw);
        assert!(!has("long") || long_without_comma(&c.raw) == 1, "{}", c.raw);
        assert_eq!(unmarked(&c.casual), has("one_sentence"), "{}", c.raw);
        assert_eq!(c.natural.ends_with('?'), has("question"), "{}", c.raw);
    }
}

fn unmarked(s: &str) -> bool {
    !s.ends_with(['.', '?', '!', '।'])
}

/// Fed its own expected text, every profile meets every bar: the fixtures agree with the scorer.
#[test]
fn expected_versions_meet_their_own_bars() {
    for (name, p) in PROFILES {
        let mut t = Tally::default();
        for c in cases() {
            let e = c.expected(p);
            tally_case(&mut t, &c.raw, e, e, &c.tags, p);
        }
        assert_eq!(missed_bars(&t, p), Vec::<&str>::new(), "{name}");
        assert_eq!((t.kept.0, t.dropped.0, t.added.0), (t.kept.1, t.dropped.1, t.added.1), "{name}");
    }
}

#[tokio::test]
#[ignore]
async fn punctuation_profiles_hold() {
    let (name, p) = profile();
    let dict = common::dict();
    let provider = provider();
    // Warm-up so the first case's time excludes model loading.
    provider.clean("Fix punctuation.", "hello").await.expect("warm-up call failed");
    let mut t = Tally::default();
    for (i, c) in cases().iter().enumerate() {
        let start = Instant::now();
        let out = clean(&c.raw, &dict, c.language(), provider.as_ref()).await;
        let ms = start.elapsed().as_millis();
        let mut one = Tally::default();
        tally_case(&mut one, &c.raw, c.expected(p), &out.text, &c.tags, p);
        let ok = out.skipped.is_none() && one.dashes == 0 && one.ends.0 == one.ends.1 && one.changed[0] <= CHANGED_WORST_MAX;
        let skip = out.skipped.map(|s| format!(" [skipped: {s:?}]")).unwrap_or_default();
        println!("case {}: {} {ms:>5} ms {}{skip}", i + 1, if ok { "ok  " } else { "FAIL" }, out.text);
        t.skipped += u32::from(out.skipped.is_some());
        tally_case(&mut t, &c.raw, c.expected(p), &out.text, &c.tags, p);
    }
    let mean = t.changed.iter().sum::<f32>() / t.changed.len().max(1) as f32;
    let worst = t.changed.iter().copied().fold(0.0, f32::max);
    let of = |(hits, total): (u32, u32)| format!("{hits}/{total}");
    println!(
        "PUNCT {name} kept {} dropped {} added {} long_missing {} grammar {} ends {} dashes {} skipped {} changed_mean {:.1}% changed_max {:.0}%",
        of(t.kept),
        of(t.dropped),
        of(t.added),
        of((t.long_missing.1 - t.long_missing.0, t.long_missing.1)),
        of(t.grammar),
        of(t.ends),
        t.dashes,
        t.skipped,
        100.0 * mean,
        100.0 * worst,
    );
    let missed = missed_bars(&t, p);
    assert!(missed.is_empty(), "{name} misses: {}", missed.join(", "));
}
