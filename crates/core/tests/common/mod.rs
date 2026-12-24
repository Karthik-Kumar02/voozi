#![allow(dead_code)]
pub mod cer;
pub mod punct;
use voozi_core::dictionary::Dictionary;
use voozi_core::settings::Punctuation;

pub const PROFILES: [(&str, Punctuation); 3] =
    [("textbook", Punctuation::Textbook), ("natural", Punctuation::Natural), ("casual", Punctuation::Casual)];

/// The profile a live benchmark runs under: BENCH_PROFILE, default natural.
pub fn profile() -> (&'static str, Punctuation) {
    let name = std::env::var("BENCH_PROFILE").unwrap_or_else(|_| "natural".into());
    *PROFILES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("unknown BENCH_PROFILE {name}"))
}

/// The spike's dictionary, shared by the swap, pipeline, and spike tests.
pub fn dict() -> Dictionary {
    let mut d = Dictionary::default();
    let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    d.upsert_manual("Karthik", v(&["Kartik", "कार्तिक"]), None, 1);
    d.upsert_manual("REA", v(&["ria", "reya", "रिया"]), None, 1);
    d.upsert_manual("Tauri", v(&["tory"]), None, 1);
    d.upsert_manual("Sanjeev", v(&["संजीव"]), None, 1);
    d.upsert_manual("Voozi", v(&["voo zee", "voozee"]), None, 1);
    d.upsert_manual("ghee", v(&["gee"]), None, 1);
    d.upsert_manual("addr", vec![], Some("12 Park Street".into()), 1);
    d
}
