//! Clip reading and character error rate, shared by the speech benchmarks.
use std::path::Path;
use voozi_core::audio::to_16k_mono;

/// A WAV file as 16 kHz mono samples.
pub fn read_wav(path: &Path) -> Vec<f32> {
    let mut wav = hound::WavReader::open(path).unwrap();
    let spec = wav.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => wav.samples::<f32>().map(|s| s.unwrap()).collect(),
        hound::SampleFormat::Int => {
            let scale = (1u32 << (spec.bits_per_sample - 1)) as f32;
            wav.samples::<i32>().map(|s| s.unwrap() as f32 / scale).collect()
        }
    };
    to_16k_mono(&samples, spec.channels, spec.sample_rate)
}

/// Lowercase, keep alphanumerics and Devanagari (U+0900..U+097F) minus the danda marks.
pub fn normalize(s: &str) -> Vec<char> {
    s.to_lowercase()
        .chars()
        .filter(|&c| c.is_alphanumeric() || (('\u{0900}'..='\u{097F}').contains(&c) && c != '।' && c != '॥'))
        .collect()
}

/// Character error rate as a fraction of the reference length.
pub fn cer(reference: &str, hyp: &str) -> f64 {
    let (r, h) = (normalize(reference), normalize(hyp));
    let mut prev: Vec<usize> = (0..=h.len()).collect();
    for (i, rc) in r.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, hc) in h.iter().enumerate() {
            cur.push((prev[j] + usize::from(rc != hc)).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[h.len()] as f64 / r.len().max(1) as f64
}
