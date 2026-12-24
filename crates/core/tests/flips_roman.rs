//! Can a Swap find the watched word in what cleanup wrote? Made-up transcripts
//! only. Live run (scripts/cleanup-gate.sh does it for each profile):
//! BENCH_BACKEND, BENCH_URL, BENCH_MODEL, BENCH_TOKEN, BENCH_PROFILE as in punct_bench.
mod common;
use common::profile;
use voozi_core::flips::{Ask, WATCH, count_words, locate_fix, watch_entry};
use voozi_core::pipeline::clean;
use voozi_core::providers::{CleanupProvider, OllamaProvider, OpenAiProvider};
use voozi_core::settings::Language;

/// Calibration knob: never loosen it to make a run pass.
const FOUND_MIN: usize = 9;

/// (watched word, transcript holding it once), every partnered word at least once.
const CASES: [(&str, &str); 10] = [
    ("नहीं", "मैं कल office नहीं आऊँगा"),
    ("नहीं", "अभी payment नहीं हुआ है please check करो"),
    ("ने", "Rohan ने मुझे report भेज दी"),
    ("ने", "client ने meeting cancel कर दी"),
    ("है", "ये file बहुत बड़ी है"),
    ("हैं", "सारे tickets अभी pending हैं"),
    ("था", "कल का session काफ़ी अच्छा था"),
    ("थी", "मेरी flight दो घंटे late थी"),
    ("थे", "वो लोग lunch पर गए थे"),
    ("थे", "पिछले हफ़्ते हम Pune में थे और बहुत मज़ा आया"),
];

#[test]
fn cases_hold_one_watched_word_each() {
    for (word, raw) in CASES {
        let entry = watch_entry(word).unwrap();
        assert!(!entry.partners.is_empty(), "{word}");
        assert_eq!(count_words(raw, &[word]), 1, "{raw}");
        assert_eq!(count_words(raw, entry.roman), 0, "{raw}");
    }
    for w in WATCH.iter().filter(|w| !w.partners.is_empty()) {
        assert!(CASES.iter().any(|c| c.0 == w.word), "no case for {}", w.word);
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

#[tokio::test]
#[ignore]
async fn cleanup_keeps_watch_words_findable() {
    let (name, p) = profile();
    let dict = common::dict();
    let provider = provider();
    provider.clean("Fix punctuation.", "hello").await.expect("warm-up call failed");
    let mut found = 0;
    for (i, (word, raw)) in CASES.iter().enumerate() {
        let entry = watch_entry(word).unwrap();
        let ask = Ask { heard: entry.word.into(), meant: entry.partners[0].into(), nth: 0 };
        let out = clean(raw, &dict, Language::Auto, p, provider.as_ref()).await;
        // A skipped cleanup hands the transcript back, which proves nothing about cleanup.
        let ok = out.skipped.is_none() && locate_fix(&out.text, raw, &ask).is_some();
        found += usize::from(ok);
        println!("case {}: {} {} {:?} in: {}", i + 1, if ok { "ok  " } else { "MISS" }, entry.roman[0], out.skipped, out.text);
    }
    println!("ROMAN {name} found {found}/{}", CASES.len());
    assert!(found >= FOUND_MIN, "watch words found: {found}/{}", CASES.len());
}
