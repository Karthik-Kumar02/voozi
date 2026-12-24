//! Private history check: re-cleans the owner's dictation history under BENCH_PROFILE (default
//! natural) and compares its punctuation with what was typed at the time. Owner's machine only, and
//! only with the owner's yes. VOOZI_HISTORY (path to a history.json) is only read, nothing is written,
//! and only numbers are printed: never dictation text, not even in a panic or assert message.
//! BENCH_BACKEND, BENCH_URL, BENCH_MODEL, BENCH_TOKEN as in punct_bench.
//! Run: VOOZI_HISTORY=<file> cargo test --release -p voozi-core --test punct_history -- --ignored --nocapture
mod common;
use common::profile;
use common::punct::{ends_ok, long_without_comma, sentences, word_edits, words};
use voozi_core::dictionary::Dictionary;
use voozi_core::history::History;
use voozi_core::pipeline::{Cleaned, clean};
use voozi_core::providers::{CleanupProvider, OllamaProvider, OpenAiProvider, Skip};
use voozi_core::settings::{Language, Punctuation};

/// The error names a position only: serde's own message can quote a dictation.
fn parse(json: &str) -> Result<History, String> {
    serde_json::from_str(json)
        .map_err(|e: serde_json::Error| format!("history did not parse at line {} column {}", e.line(), e.column()))
}

/// Counts over one set of texts: today's cleanup, or the re-clean.
#[derive(Default)]
struct Side {
    sentences: usize,
    long: usize,
    ended: usize,
}

impl Side {
    fn add(&mut self, text: &str, p: Punctuation) {
        self.sentences += sentences(text).len();
        self.long += long_without_comma(text);
        self.ended += usize::from(ends_ok(text, p));
    }

    fn long_per_100(&self) -> f32 {
        100.0 * self.long as f32 / self.sentences.max(1) as f32
    }
}

#[derive(Default)]
struct Check {
    n: usize,
    today: Side,
    new: Side,
    changed: f32,
    skipped: usize,
    guard: usize,
}

impl Check {
    fn add(&mut self, today: &str, out: &Cleaned, p: Punctuation) {
        self.n += 1;
        // Today's cleanup had no profiles: it counts as ended when it has an end mark.
        self.today.add(today, Punctuation::Textbook);
        self.new.add(&out.text, p);
        let before = words(today);
        self.changed += word_edits(&words(&out.text), &before) as f32 / before.len().max(1) as f32;
        self.skipped += usize::from(out.skipped.is_some());
        self.guard += usize::from(out.skipped == Some(Skip::Replied));
    }

    fn changed_mean(&self) -> f32 {
        100.0 * self.changed / self.n.max(1) as f32
    }

    fn line(&self, name: &str) -> String {
        let share = |side: &Side| 100.0 * side.ended as f32 / self.n.max(1) as f32;
        format!(
            "HISTORY {name} n {} long_no_comma_per_100_sentences today {:.1} {name} {:.1} end_marks today {:.1}% {name} {:.1}% changed_mean {:.1}% skipped {} guard {}",
            self.n,
            self.today.long_per_100(),
            self.new.long_per_100(),
            share(&self.today),
            share(&self.new),
            self.changed_mean(),
            self.skipped,
            self.guard,
        )
    }
}

fn provider() -> Box<dyn CleanupProvider> {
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
fn history_json_parses() {
    let json = r#"{"version":1,"items":[
        {"at_ms":1,"raw":"see you at five","cleaned":"See you at five.","final_text":null,"app":"Notes"},
        {"at_ms":2,"raw":"we should move the review to thursday because half the team is travelling on wednesday and nobody has read the draft yet","cleaned":"we should move the review to thursday because half the team is travelling on wednesday and nobody has read the draft yet","final_text":null,"app":null}]}"#;
    let history = parse(json).unwrap();
    let mut c = Check::default();
    for (item, (text, skipped)) in history.items.iter().zip([
        ("See you at five.", None),
        ("We should move the review to Thursday, because half the team is travelling on Wednesday and nobody has read the draft yet.", Some(Skip::Replied)),
    ]) {
        c.add(&item.cleaned, &Cleaned { text: text.into(), skipped, used_words: vec![] }, Punctuation::Natural);
    }
    assert_eq!(
        c.line("natural"),
        "HISTORY natural n 2 long_no_comma_per_100_sentences today 50.0 natural 0.0 end_marks today 50.0% natural 100.0% changed_mean 0.0% skipped 1 guard 1"
    );
}

#[test]
fn a_parse_error_never_quotes_the_file() {
    let e = parse(r#"{"version":"a private sentence","items":[]}"#).unwrap_err();
    assert!(!e.contains("private"), "{e}");
}

#[tokio::test]
#[ignore]
async fn history_check() {
    let (name, p) = profile();
    let provider = provider();
    provider.clean("Fix punctuation.", "hello").await.expect("warm-up call failed");
    // From here a panic message made at run time could quote a dictation: print only fixed ones.
    std::panic::set_hook(Box::new(|info| {
        let fixed = info.payload().downcast_ref::<&str>().unwrap_or(&"(message withheld)");
        eprintln!("panic at {}: {fixed}", info.location().map(ToString::to_string).unwrap_or_default());
    }));
    let path = std::env::var_os("VOOZI_HISTORY").expect("VOOZI_HISTORY");
    let json = std::fs::read_to_string(path).unwrap_or_else(|_| panic!("cannot read VOOZI_HISTORY"));
    let history = parse(&json).unwrap_or_else(|e| {
        println!("{e}");
        panic!("history did not parse")
    });
    let dict = Dictionary::default();
    let mut c = Check::default();
    for item in history.items.iter().filter(|i| !i.raw.trim().is_empty()) {
        let out = clean(&item.raw, &dict, Language::Auto, p, provider.as_ref()).await;
        c.add(&item.cleaned, &out, p);
    }
    println!("{}", c.line(name));
    assert!(c.n > 0, "no dictations in the history");
    assert!(c.new.long_per_100() <= c.today.long_per_100() / 2.0, "long sentences without a comma: over half of today's");
    assert!(c.new.ended == c.n, "end marks: under 100%");
    assert!(c.changed_mean() <= 10.0, "words changed: mean over 10%");
}
