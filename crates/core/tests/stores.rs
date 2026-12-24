use voozi_core::dictionary::Dictionary;
use voozi_core::history::{History, HistoryItem};
use voozi_core::settings::{Language, LocalEngineKind, ProviderKind, Punctuation, Settings, plain_app_name, punctuation_presets};
use voozi_core::store;

fn item(at_ms: i64) -> HistoryItem {
    HistoryItem { at_ms, raw: "r".into(), cleaned: "c".into(), final_text: None, app: None }
}

#[test]
fn upsert_then_get_case_insensitive() {
    let mut d = Dictionary::default();
    d.upsert_manual("Karthik", vec!["Kartik".into()], None, 10);
    let e = d.get("karthik").expect("found");
    assert_eq!(e.word, "Karthik");
    assert_eq!(e.heard_as, vec!["Kartik"]);
    assert_eq!(e.created, 10);
}

#[test]
fn remove_and_star() {
    let mut d = Dictionary::default();
    d.upsert_manual("Tauri", vec![], None, 1);
    assert!(d.set_starred("tauri", true));
    assert!(d.get("Tauri").unwrap().starred);
    assert!(!d.set_starred("nope", true));
    assert!(d.remove("TAURI"));
    assert!(d.get("Tauri").is_none());
    assert!(!d.remove("Tauri"));
}

#[test]
fn hints_order_starred_then_uses() {
    let mut d = Dictionary::default();
    d.upsert_manual("Alpha", vec!["alfa".into()], None, 1);
    d.upsert_manual("Beta", vec!["bayta".into()], None, 1);
    d.upsert_manual("Gamma", vec![], None, 1);
    for _ in 0..5 { d.record_use("Beta", 2); }
    d.record_use("Gamma", 2);
    d.set_starred("Alpha", true);
    let h = d.hints(10);
    let words: Vec<_> = h.iter().map(|(w, _)| w.as_str()).collect();
    assert_eq!(words, vec!["Alpha", "Beta", "Gamma"]);
    assert_eq!(h[0].1, vec!["alfa"]);
    assert_eq!(d.hints(2).len(), 2);
}

#[test]
fn hints_skip_replace_with() {
    let mut d = Dictionary::default();
    d.upsert_manual("addr", vec![], Some("12 Park Street".into()), 1);
    d.upsert_manual("REA", vec!["ria".into()], None, 1);
    d.get_mut("REA").unwrap().hint_only.push("reya".into());
    let h = d.hints(10);
    assert_eq!(h, vec![("REA".to_string(), vec!["ria".to_string(), "reya".to_string()])]);
}

#[test]
fn import_merges_by_word() {
    let mut d = Dictionary::default();
    d.upsert_manual("Karthik", vec!["Kartik".into()], None, 1);
    let mut other = Dictionary::default();
    other.upsert_manual("karthik", vec!["Kartik".into(), "Kartic".into()], None, 2);
    other.upsert_manual("Tauri", vec!["tory".into()], None, 2);
    let added = d.import_json(&other.export_json()).unwrap();
    assert_eq!(added, 1);
    assert_eq!(d.get("Karthik").unwrap().heard_as, vec!["Kartik", "Kartic"]);
    assert!(d.get("Tauri").is_some());
    assert_eq!(d.entries.len(), 2);
}

#[test]
fn history_caps_at_100() {
    let mut h = History::default();
    for i in 0..105 { h.push(item(i)); }
    assert_eq!(h.items.len(), 100);
    assert_eq!(h.items.front().unwrap().at_ms, 5);
    h.set_final(104, "done".into());
    assert_eq!(h.items.back().unwrap().final_text.as_deref(), Some("done"));
    h.clear();
    assert!(h.items.is_empty());
}

#[test]
fn settings_defaults() {
    let s = Settings::default();
    assert_eq!(s.version, 1);
    assert_eq!(s.language, Language::Auto);
    assert_eq!(s.provider, ProviderKind::Local);
    assert!(s.learn_from_corrections);
    assert!(s.keep_history);
    assert_eq!(s.whisper_model, "ggml-large-v3-turbo-q8_0.bin");
    assert!(!s.hotkey.is_empty());
}

#[test]
fn save_load_roundtrip_and_missing_file_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.json");
    let empty: Dictionary = store::load(&path).unwrap();
    assert_eq!(empty.version, 1);
    assert!(empty.entries.is_empty());
    let mut d = Dictionary::default();
    d.upsert_manual("Karthik", vec![], None, 1);
    store::save(&path, &d).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.replace([' ', '\n'], "").contains("\"version\":1"));
    let back: Dictionary = store::load(&path).unwrap();
    assert_eq!(back.entries.len(), 1);
    assert!(!path.with_extension("json.tmp").exists());
}

#[test]
fn corrupt_file_is_set_aside_not_overwritten() {
    use voozi_core::store::load_or_set_aside;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.json");
    std::fs::write(&path, "{ not json").unwrap();
    let d: voozi_core::dictionary::Dictionary = load_or_set_aside(&path);
    assert!(d.entries.is_empty());
    assert!(!path.exists(), "bad file moved out of the way");
    let kept: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert!(kept.iter().any(|n| n.starts_with("dictionary.json.bad-")), "{kept:?}");
    assert_eq!(std::fs::read_to_string(dir.path().join(&kept[0])).unwrap(), "{ not json");
    // A missing file is just the default, nothing set aside.
    let _: voozi_core::dictionary::Dictionary = load_or_set_aside(&dir.path().join("history.json"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn v1_file_loads_as_ollama_upgrader() {
    let v1 = r#"{"version":1,"language":"auto","provider":"local","hotkey":"Fn","learn_from_corrections":true,"keep_history":true,"whisper_model":"ggml-large-v3-turbo-q8_0.bin"}"#;
    let s: Settings = serde_json::from_str(v1).unwrap();
    assert_eq!(s.local_engine, LocalEngineKind::Ollama);
    assert_eq!(s.speed, None);
    assert_eq!(s.mic, None);
    assert!(!s.builtin_offer_done);
}

#[test]
fn files_with_the_old_speed_setting_still_load() {
    for speed in ["best", "fast"] {
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v["speed"] = speed.into();
        assert!(serde_json::from_value::<Settings>(v).is_ok(), "{speed}");
    }
}

#[test]
fn mic_setting_round_trips_and_old_files_mean_default() {
    let s = Settings { mic: Some("MacBook Pro Microphone".into()), ..Settings::default() };
    let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(back.mic.as_deref(), Some("MacBook Pro Microphone"));
    assert_eq!(Settings::default().mic, None);
}

#[test]
fn new_install_defaults_to_bundled() {
    let s = Settings::default();
    assert_eq!(s.local_engine, LocalEngineKind::Bundled);
    assert!(s.builtin_offer_done);
    assert!(s.bundled());
    assert!(!Settings { local_engine: LocalEngineKind::Ollama, ..s.clone() }.bundled());
    assert!(!Settings { provider: ProviderKind::Haiku, ..s }.bundled());
}

#[test]
fn v2_file_still_parses_with_015_struct() {
    // The 0.1.5 types, copied as they shipped: a v2 file must not trip them.
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    #[allow(dead_code)]
    enum Language015 { English, Hindi, Hinglish, Auto }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    #[allow(dead_code)]
    enum ProviderKind015 { Local, GeminiFree, GeminiPaid, Haiku }
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct Settings015 {
        version: u32,
        language: Language015,
        provider: ProviderKind015,
        hotkey: String,
        learn_from_corrections: bool,
        keep_history: bool,
        whisper_model: String,
    }
    let v2 = serde_json::to_string(&Settings::default()).unwrap();
    serde_json::from_str::<Settings015>(&v2).unwrap();
}

#[test]
fn backup_v1_once_skips_a_v2_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), r#"{"provider":"local","local_engine":"bundled"}"#).unwrap();
    store::backup_v1_once(dir.path());
    assert!(!dir.path().join("settings.v1.json").exists());
}

#[test]
fn backup_v1_once_copies_only_once() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), "a").unwrap();
    store::backup_v1_once(dir.path());
    std::fs::write(dir.path().join("settings.json"), "b").unwrap();
    store::backup_v1_once(dir.path());
    assert_eq!(std::fs::read_to_string(dir.path().join("settings.v1.json")).unwrap(), "a");
}

fn old_install(root: &std::path::Path) -> std::path::PathBuf {
    let old = root.join("old");
    std::fs::create_dir_all(old.join("models")).unwrap();
    std::fs::write(old.join("settings.json"), "{}").unwrap();
    std::fs::write(old.join("dictionary.json"), "[]").unwrap();
    std::fs::write(old.join("history.json"), "[]").unwrap();
    std::fs::write(old.join("models/fake.bin"), [1u8, 2, 3, 4]).unwrap();
    old
}

#[test]
fn move_takes_the_whole_old_folder() {
    let t = tempfile::tempdir().unwrap();
    let old = old_install(t.path());
    let new = t.path().join("new");
    assert_eq!(store::move_old_data_once(&old, &new, || false), store::Move::Moved);
    for f in ["settings.json", "dictionary.json", "history.json", "models/fake.bin"] {
        assert!(new.join(f).exists(), "{f}");
    }
    assert!(!old.exists());
}

#[test]
fn move_skips_when_both_have_settings() {
    let t = tempfile::tempdir().unwrap();
    let old = old_install(t.path());
    let new = t.path().join("new");
    std::fs::create_dir(&new).unwrap();
    std::fs::write(new.join("settings.json"), "new").unwrap();
    assert_eq!(store::move_old_data_once(&old, &new, || false), store::Move::Skipped);
    assert_eq!(std::fs::read_to_string(old.join("settings.json")).unwrap(), "{}");
    assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "new");
}

#[test]
fn move_skips_when_neither_exists() {
    let t = tempfile::tempdir().unwrap();
    let (old, new) = (t.path().join("old"), t.path().join("new"));
    assert_eq!(store::move_old_data_once(&old, &new, || false), store::Move::Skipped);
    assert!(!old.exists() && !new.exists());
}

#[test]
fn move_replaces_an_empty_new_folder() {
    let t = tempfile::tempdir().unwrap();
    let old = old_install(t.path());
    let new = t.path().join("new");
    std::fs::create_dir(&new).unwrap();
    assert_eq!(store::move_old_data_once(&old, &new, || false), store::Move::Moved);
    assert!(new.join("models/fake.bin").exists());
}

#[test]
fn move_fails_safe_into_a_non_empty_new_folder() {
    let t = tempfile::tempdir().unwrap();
    let old = old_install(t.path());
    let new = t.path().join("new");
    std::fs::create_dir(&new).unwrap();
    std::fs::write(new.join("other.txt"), "x").unwrap();
    assert!(matches!(store::move_old_data_once(&old, &new, || false), store::Move::Failed(_)));
    assert!(old.join("settings.json").exists());
    assert!(!new.join("settings.json").exists());
}

#[cfg(unix)]
#[test]
fn move_fails_under_read_only_parent() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("p");
    std::fs::create_dir(&p).unwrap();
    let old = old_install(&p);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o555)).unwrap();
    let r = store::move_old_data_once(&old, &p.join("new"), || false);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(r, store::Move::Failed(_)));
    assert!(old.join("settings.json").exists());
}

#[test]
fn move_waits_while_old_app_runs() {
    let t = tempfile::tempdir().unwrap();
    let old = old_install(t.path());
    let new = t.path().join("new");
    assert_eq!(store::move_old_data_once(&old, &new, || true), store::Move::OldAppRunning);
    assert!(old.join("settings.json").exists());
    assert!(!new.exists());
}

#[test]
fn old_windows_hotkey_loads_as_fn_and_saves_as_fn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let json = |k: &str| format!(r#"{{"version":1,"language":"auto","provider":"local","hotkey":"{k}","learn_from_corrections":true,"keep_history":true,"whisper_model":"ggml-large-v3-turbo-q8_0.bin"}}"#);
    std::fs::write(&path, json("Ctrl+Win")).unwrap();
    let s: Settings = store::load(&path).unwrap();
    assert_eq!(s.hotkey, "Fn");
    store::save(&path, &s).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains(r#""hotkey": "Fn""#));
    std::fs::write(&path, json("RightAlt")).unwrap();
    assert_eq!(store::load::<Settings>(&path).unwrap().hotkey, "RightAlt");
}

#[test]
fn punctuation_defaults_and_presets() {
    let s = Settings::default();
    assert_eq!(s.punctuation, Punctuation::Natural);
    for app in ["Messages", "WhatsApp", "Slack", "Discord", "Telegram"] {
        assert_eq!(s.punctuation_for(Some(app)), Punctuation::Casual, "{app}");
    }
    assert_eq!(s.punctuation_apps.len(), 5);
}

#[test]
fn old_settings_file_gets_presets() {
    // A settings file written before this piece: no punctuation fields.
    let mut v = serde_json::to_value(Settings::default()).unwrap();
    v.as_object_mut().unwrap().retain(|k, _| !k.starts_with("punctuation"));
    let s: Settings = serde_json::from_value(v).unwrap();
    assert_eq!(s.punctuation, Punctuation::Natural);
    assert_eq!(s.punctuation_apps, punctuation_presets());
}

#[test]
fn app_rule_matches_any_case() {
    let s = Settings { punctuation: Punctuation::Textbook, ..Settings::default() };
    assert_eq!(s.punctuation_for(Some("slack")), Punctuation::Casual);
    assert_eq!(s.punctuation_for(Some(" WHATSAPP ")), Punctuation::Casual);
    assert_eq!(s.punctuation_for(Some("Mail")), Punctuation::Textbook);
}

#[test]
fn no_app_uses_default() {
    let mut s = Settings { punctuation: Punctuation::Casual, ..Settings::default() };
    s.punctuation_apps.clear();
    assert_eq!(s.punctuation_for(None), Punctuation::Casual);
    assert_eq!(s.punctuation_for(Some("")), Punctuation::Casual);
}

#[test]
fn emptied_app_rules_stay_empty() {
    let mut s = Settings::default();
    s.punctuation_apps.clear();
    s.punctuation = Punctuation::Textbook;
    let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert!(back.punctuation_apps.is_empty());
    assert_eq!(back, s);
}

#[test]
fn app_names_match_despite_invisible_direction_marks() {
    // macOS reports WhatsApp's name with a leading U+200E.
    let mut s = Settings::default();
    assert_eq!(s.punctuation_for(Some("\u{200e}WhatsApp")), Punctuation::Casual);
    // A rule pasted with marks matches the clean name too.
    s.punctuation_apps.insert("\u{2067}Mail\u{2069}".into(), Punctuation::Textbook);
    assert_eq!(s.punctuation_for(Some("mail")), Punctuation::Textbook);
    let marks = "\u{200e}\u{200f}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}";
    assert_eq!(plain_app_name(&format!("{marks}Notes{marks}")), "Notes");
}

#[test]
fn unknown_style_reads_as_default_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut v = serde_json::to_value(Settings::default()).unwrap();
    v["hotkey"] = "RightAlt".into();
    v["punctuation"] = "formal".into();
    v["punctuation_apps"] = serde_json::json!({"Mail": "shouty", "Slack": "casual"});
    std::fs::write(&path, v.to_string()).unwrap();
    let s: Settings = store::load(&path).unwrap();
    assert_eq!(s.hotkey, "RightAlt");
    assert_eq!(s.punctuation, Punctuation::Natural);
    assert_eq!(s.punctuation_apps["Mail"], Punctuation::Natural);
    assert_eq!(s.punctuation_apps["Slack"], Punctuation::Casual);
}
