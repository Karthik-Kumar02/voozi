use voozi_core::audio::{
    CEILING, MAX_GAIN_DB, SILENT_DB, auto_level, downmix, rms, speech_level_db, to_16k_mono,
};

#[test]
fn stereo_48k_to_16k_mono_length() {
    let stereo = vec![0.25f32; 48_000 * 2];
    let out = to_16k_mono(&stereo, 2, 48_000);
    assert_eq!(out.len(), 16_000);
    assert!(out.iter().all(|s| (s - 0.5).abs() < 1e-6));
}

#[test]
fn mono_16k_passthrough() {
    let s: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
    assert_eq!(to_16k_mono(&s, 1, 16_000), s);
}

#[test]
fn three_quiet_channels_gain_about_9_5_db() {
    let one: Vec<f32> = (0..960).map(|i| (i as f32 * 0.05).sin() * 0.001).collect();
    let three: Vec<f32> = one.iter().flat_map(|s| [*s, *s, *s]).collect();
    let gain = 20.0 * (rms(&downmix(&three, 3)) / rms(&one)).log10();
    assert!((gain - 9.54).abs() < 0.1, "{gain}");
}

#[test]
fn one_channel_is_unchanged() {
    let s: Vec<f32> = (0..100).map(|i| i as f32 / 100.0 - 0.5).collect();
    assert_eq!(downmix(&s, 1), s);
}

#[test]
fn two_loud_channels_clamp() {
    assert_eq!(downmix(&[0.9, 0.9, -0.8, -0.7, 0.25, 0.25], 2), vec![1.0, -1.0, 0.5]);
    assert!(downmix(&[1.0; 64], 4).iter().all(|s| *s == 1.0));
    assert_eq!(downmix(&[0.1, 0.2, 0.3], 2), vec![0.1 + 0.2]); // partial frame dropped
}

#[test]
fn rms_of_silence_is_zero() {
    assert_eq!(rms(&[0.0; 320]), 0.0);
    assert_eq!(rms(&[]), 0.0);
    assert!((rms(&[0.5, -0.5]) - 0.5).abs() < 1e-6);
}

#[test]
fn whisper_prompt_is_mixed_script_except_for_english() {
    use voozi_core::asr::initial_prompt;
    use voozi_core::settings::Language;
    assert_eq!(initial_prompt(Language::English), None);
    for lang in [Language::Auto, Language::Hinglish, Language::Hindi] {
        let p = initial_prompt(lang).unwrap();
        assert!(p.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c)), "{lang:?}: no Devanagari");
        assert!(p.split_whitespace().any(|w| w.chars().all(|c| c.is_ascii_alphabetic())), "{lang:?}: no Latin word");
    }
}

#[test]
fn missing_cpu_features_names_each_gap() {
    use voozi_core::asr::cpu_error;
    assert_eq!(cpu_error(&[]), None);
    let msg = cpu_error(&["avx2", "fma"]).unwrap();
    assert!(msg.contains("avx2, fma"), "{msg}");
    assert!(msg.contains("2013"), "{msg}");
}

#[test]
fn build_machine_has_every_cpu_feature() {
    // CI runners and every Apple Silicon Mac meet the floor; this proves the probe runs.
    assert!(voozi_core::asr::missing_cpu_features().is_empty());
}

/// Needs the Whisper model: VOOZI_MODEL=~/Downloads/ggml-large-v3-turbo-q8_0.bin
#[test]
#[ignore]
fn whisper_transcribes_fixture() {
    use voozi_core::asr::{Transcriber, WhisperAsr};
    use voozi_core::settings::Language;
    let model = std::env::var("VOOZI_MODEL").expect("set VOOZI_MODEL");
    let asr = WhisperAsr::load(std::path::Path::new(&model)).unwrap();
    let mut wav = hound::WavReader::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/hello.wav")).unwrap();
    let spec = wav.spec();
    let samples: Vec<f32> = wav.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
    let pcm = to_16k_mono(&samples, spec.channels, spec.sample_rate);
    let text = asr.transcribe(&pcm, Language::Auto).unwrap();
    assert!(text.to_lowercase().contains("hello"), "got: {text}");
}

/// 2 s at 16 kHz of a 200 Hz sine, 300 ms on / 200 ms off, whose speech level is `level_db`.
fn bursts(level_db: f32) -> Vec<f32> {
    let amp = 10f32.powf(level_db / 20.0) * 2f32.sqrt();
    (0..32_000)
        .map(|i| if i % 8_000 < 4_800 { amp * (2.0 * std::f32::consts::PI * 200.0 * i as f32 / 16_000.0).sin() } else { 0.0 })
        .collect()
}

/// 2 s of LCG white noise scaled to `level_db` RMS.
fn hiss(level_db: f32) -> Vec<f32> {
    let mut x = 1u32;
    let raw: Vec<f32> = (0..32_000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            x as f32 / u32::MAX as f32 * 2.0 - 1.0
        })
        .collect();
    let k = 10f32.powf(level_db / 20.0) / rms(&raw);
    raw.iter().map(|s| s * k).collect()
}

#[test]
fn speech_level_ignores_pauses() {
    assert!((speech_level_db(&bursts(-40.0)) + 40.0).abs() < 0.5);
    assert_eq!(speech_level_db(&[]), SILENT_DB);
}

#[test]
fn quiet_speech_is_raised() {
    for (input, want) in [(-45.0, -20.0), (-55.0, -25.0)] {
        let mut s = bursts(input);
        auto_level(&mut s);
        let got = speech_level_db(&s);
        assert!((got - want).abs() < 1.0, "{input} -> {got}");
    }
}

#[test]
fn normal_speech_is_untouched() {
    let mut s = bursts(-15.0);
    let before = s.clone();
    assert_eq!(auto_level(&mut s), 0.0);
    assert_eq!(s, before);
}

#[test]
fn quiet_speech_with_a_click_never_passes_minus_1_dbfs() {
    let mut s = bursts(-50.0);
    s[1000] = 1.0;
    s[2000] = -1.0;
    assert!(auto_level(&mut s) > 0.0);
    assert!(s.iter().all(|x| x.abs() <= CEILING), "{}", s.iter().fold(0.0f32, |m, x| m.max(x.abs())));
}

#[test]
fn silence_stays_silent() {
    let mut s = vec![0.0; 32_000];
    auto_level(&mut s);
    assert!(s.iter().all(|x| *x == 0.0));
}

#[test]
fn boost_stops_at_the_cap() {
    let mut s = bursts(-90.0);
    assert_eq!(auto_level(&mut s), MAX_GAIN_DB);
    assert!((speech_level_db(&s) + 60.0).abs() < 1.0);
}

#[test]
fn steady_noise_is_not_boosted() {
    let mut s = hiss(-70.0);
    assert_eq!(auto_level(&mut s), 0.0);
}

#[test]
fn noise_with_a_click_is_not_boosted() {
    let mut s = hiss(-70.0);
    let amp = 10f32.powf(-40.0 / 20.0) * 2f32.sqrt();
    for (i, x) in s[16_000..16_320].iter_mut().enumerate() {
        *x = amp * (2.0 * std::f32::consts::PI * 1_000.0 * i as f32 / 16_000.0).sin();
    }
    assert_eq!(auto_level(&mut s), 0.0);
}
