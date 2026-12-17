//! Audio helpers: whatever the mic gives us becomes 16 kHz mono for Whisper.

const TARGET_RATE: u32 = 16_000;

/// Sum each interleaved frame's channels, clamped to [-1, 1]. A quiet
/// multi-capsule mic adds up instead of averaging down; a trailing partial frame is dropped.
pub fn downmix(samples: &[f32], channels: u16) -> Vec<f32> {
    let ch = channels.max(1) as usize;
    samples.chunks_exact(ch).map(|f| f.iter().sum::<f32>().clamp(-1.0, 1.0)).collect()
}

/// Sum interleaved channels (a quiet multi-capsule mic adds up), clamp, then resample to 16 kHz.
// ponytail: linear resample, fine for speech; use rubato if accuracy suffers
pub fn to_16k_mono(samples: &[f32], channels: u16, rate: u32) -> Vec<f32> {
    let mono = downmix(samples, channels);
    if rate == TARGET_RATE || mono.is_empty() {
        return mono;
    }
    let out_len = (mono.len() as u64 * TARGET_RATE as u64 / rate as u64) as usize;
    let step = rate as f64 / TARGET_RATE as f64;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * step;
            let j = pos as usize;
            let frac = (pos - j as f64) as f32;
            let a = mono[j];
            let b = *mono.get(j + 1).unwrap_or(&a);
            a + (b - a) * frac
        })
        .collect()
}

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}
