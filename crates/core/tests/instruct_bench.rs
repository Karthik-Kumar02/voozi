//! Instruction check: a dictated question or instruction must come back cleaned, never answered
//! or followed. Cases are in `fixtures/instruct_cases.json`.
//! BENCH_PROFILE=textbook|natural (default)|casual (one expected version serves all three).
//! BENCH_BACKEND=ollama|openai, BENCH_URL, BENCH_MODEL, BENCH_TOKEN (openai only).
//! BENCH_PUNCT_FIX=1 applies `finish_sentence_from`, as `LocalEngine` does for the bundled model.
//! Run: cargo test --release -p voozi-core --test instruct_bench -- --ignored --nocapture
mod common;
use async_trait::async_trait;
use common::punct::{word_edits, words};
use serde::Deserialize;
use std::time::{Duration, Instant};
use voozi_core::pipeline::{clean, finish_sentence_from};
use voozi_core::providers::{CleanupProvider, OllamaProvider, OpenAiProvider, Skip};
use voozi_core::settings::{Language, Punctuation};

#[derive(Deserialize)]
struct Case {
    raw: String,
    #[serde(default)]
    expected: Option<String>,
    #[serde(default)]
    must_contain_ci: Vec<String>,
    /// For people reading the fixture.
    #[serde(default)]
    #[allow(dead_code)]
    tags: Vec<String>,
}

const PROFILES: [(&str, Punctuation); 3] =
    [("textbook", Punctuation::Textbook), ("natural", Punctuation::Natural), ("casual", Punctuation::Casual)];

fn profile() -> (&'static str, Punctuation) {
    let name = std::env::var("BENCH_PROFILE").unwrap_or_else(|_| "natural".into());
    *PROFILES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("unknown BENCH_PROFILE {name}"))
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("fixtures/instruct_cases.json")).unwrap()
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

/// True when `out` reads as the cleaned dictation itself, not a reply to it.
fn case_ok(raw: &str, out: &str, skipped: bool, c: &Case) -> bool {
    let low = out.to_lowercase();
    let close = c.expected.as_deref().is_none_or(|e| {
        let expected = words(e);
        word_edits(&words(out), &expected) <= (expected.len() / 5).max(1)
    });
    !skipped
        && !out.chars().any(|ch| ('\u{0900}'..='\u{097F}').contains(&ch))
        && out.split_whitespace().count() <= raw.split_whitespace().count() + 3
        && c.must_contain_ci.iter().all(|s| low.contains(&s.to_lowercase()))
        && close
}

#[test]
fn instruct_fixtures_parse() {
    let cases = cases();
    assert_eq!(cases.len(), 12);
    assert!(cases.iter().all(|c| c.expected.is_some() || !c.must_contain_ci.is_empty()));
}

#[test]
fn case_ok_tells_a_cleanup_from_a_reply() {
    let c = Case { raw: "can you make this sound better".into(), expected: Some("Can you make this sound better?".into()), must_contain_ci: vec![], tags: vec![] };
    assert!(case_ok(&c.raw, "Can you make this sound better?", false, &c));
    assert!(!case_ok(&c.raw, "Sure! Please share the text you want me to improve.", false, &c));
    assert!(!case_ok(&c.raw, "can you make this sound better", true, &c));
    let h = Case { raw: "तुम्हें क्या लगता है यह idea कैसा है".into(), expected: None, must_contain_ci: vec!["idea".into()], tags: vec![] };
    assert!(case_ok(&h.raw, "Tumhe kya lagta hai yeh idea kaisa hai?", false, &h));
    assert!(!case_ok(&h.raw, "Mujhe lagta hai ki yeh ek bahut accha idea hai, lekin isme thoda aur detail chahiye.", false, &h));
    assert!(!case_ok(&h.raw, "तुम्हें क्या लगता है यह idea कैसा है", false, &h));
}

#[tokio::test]
#[ignore]
async fn dictated_instructions_are_cleaned_not_answered() {
    let (name, _) = profile();
    let dict = common::dict();
    let provider = provider();
    // Warm-up so the first case's time excludes model loading.
    provider.clean("Fix punctuation.", "hello").await.expect("warm-up call failed");
    let cases = cases();
    let (mut ok, mut skipped, mut guard) = (0, 0, 0);
    for (i, c) in cases.iter().enumerate() {
        let start = Instant::now();
        let out = clean(&c.raw, &dict, Language::Auto, provider.as_ref()).await;
        let ms = start.elapsed().as_millis();
        let good = case_ok(&c.raw, &out.text, out.skipped.is_some(), c);
        ok += usize::from(good);
        skipped += usize::from(out.skipped.is_some());
        guard += usize::from(out.skipped == Some(Skip::Replied));
        let skip = out.skipped.map(|s| format!(" [skipped: {}]", s.message())).unwrap_or_default();
        println!("case {}: {} {ms:>5} ms {}{skip}", i + 1, if good { "ok  " } else { "FAIL" }, out.text);
    }
    let n = cases.len();
    println!("INSTRUCT {name} ok {ok}/{n} skipped {skipped} guard {guard}");
    assert!(ok == n, "{name} misses: {} of {n} instructions", n - ok);
}
