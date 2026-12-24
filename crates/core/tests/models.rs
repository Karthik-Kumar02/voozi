use voozi_core::asr::WHISPER_MODELS;
use voozi_core::models::{CATALOG, EngineKind, MIRROR_BASE, mirror_url, model, total_bytes};

#[test]
fn voozi_mini_is_the_only_model() {
    assert_eq!(model().id, "mlx-voozi-mini-1");
    assert_eq!(CATALOG.len(), 1);
    assert_eq!(model().engine, EngineKind::Mlx);
    assert!(total_bytes(model()) <= 1_300_000_000);
}

#[test]
fn catalog_is_well_formed() {
    let mut ids: Vec<_> = CATALOG.iter().map(|s| s.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), CATALOG.len(), "duplicate ids");
    for spec in CATALOG {
        assert!(!spec.files.is_empty(), "{} has no files", spec.id);
        for f in spec.files {
            let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
            assert!(
                f.sha256.len() == 64 && f.sha256.chars().all(hex),
                "{} {}",
                spec.id,
                f.name
            );
            assert!(f.size > 0, "{} {}", spec.id, f.name);
            let rev = f
                .url
                .split("/resolve/")
                .nth(1)
                .and_then(|r| r.split('/').next())
                .unwrap_or("");
            assert!(
                rev.len() == 40 && rev.chars().all(hex),
                "{} unpinned url {}",
                spec.id,
                f.url
            );
            assert!(
                f.url.ends_with(&format!("/{}", f.name)),
                "{} url {}",
                spec.id,
                f.url
            );
        }
    }
}

#[test]
fn mirror_url_format() {
    let spec = model();
    let f = spec
        .files
        .iter()
        .find(|f| f.name == "model.safetensors")
        .unwrap();
    assert_eq!(
        mirror_url(spec, f),
        format!("{MIRROR_BASE}/mlx-voozi-mini-1/model.safetensors")
    );
}

/// Whisper downloads like the engine models (resume, retry, sha256), so its table must be
/// pinned the same way: a fixed commit, a size and a sha256 per file.
#[test]
fn whisper_models_are_pinned() {
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    for f in &WHISPER_MODELS {
        assert!(f.sha256.len() == 64 && f.sha256.chars().all(hex), "{}", f.name);
        assert!(f.size > 0, "{}", f.name);
        let rev = f.url.split("/resolve/").nth(1).and_then(|r| r.split('/').next()).unwrap_or("");
        assert!(rev.len() == 40 && rev.chars().all(hex), "unpinned url {}", f.url);
        assert!(f.url.ends_with(&format!("/{}", f.name)), "{}", f.url);
    }
}
