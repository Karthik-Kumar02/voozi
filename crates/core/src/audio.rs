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

/// Level measurement frame: 20 ms at 16 kHz.
pub const FRAME: usize = 320;
/// Speech quieter than this (dBFS) gets raised.
pub const BOOST_BELOW_DB: f32 = -26.0;
/// Level the boosted speech aims for (dBFS).
pub const TARGET_DB: f32 = -20.0;
pub const MAX_GAIN_DB: f32 = 30.0;
/// -1 dBFS: nothing leaves `auto_level` louder than this after a boost.
pub const CEILING: f32 = 0.891_25;
/// The median frame of the louder half must beat the median frame of the quieter half by this much, or it is
/// steady noise (even with a click in it), not speech. Medians, so a few transient frames cannot pass it.
pub const SPEECH_DYNAMICS_DB: f32 = 6.0;
pub const SILENT_DB: f32 = -120.0;
const KNEE: f32 = 0.5;

fn to_db(mean_square: f32) -> f32 {
    (10.0 * mean_square.log10()).max(SILENT_DB)
}

/// Frame powers (mean squares) as `(louder-half mean, louder-half median, quieter-half median)`; the louder half
/// gets `ceil(n / 2)` frames. The mean is the speech level, the medians (75th and 25th percentile frames) feed the
/// dynamics test.
fn half_levels(samples: &[f32]) -> Option<(f32, f32, f32)> {
    let mut frames: Vec<f32> =
        samples.as_chunks::<FRAME>().0.iter().map(|f| f.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).collect();
    if frames.is_empty() {
        return None;
    }
    frames.sort_by(|a, b| b.total_cmp(a));
    let (loud, quiet) = frames.split_at(frames.len().div_ceil(2));
    let mean = |h: &[f32]| if h.is_empty() { 0.0 } else { h.iter().sum::<f32>() / h.len() as f32 };
    Some((mean(loud), loud[loud.len() / 2], quiet.get(quiet.len() / 2).copied().unwrap_or(0.0)))
}

/// Level in dB of the louder half of the 20 ms frames, so pauses do not drag it down.
pub fn speech_level_db(samples_16k: &[f32]) -> f32 {
    half_levels(samples_16k).map_or(SILENT_DB, |(loud, ..)| to_db(loud))
}

fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= KNEE {
        return x;
    }
    let room = CEILING - KNEE;
    (KNEE + room * ((a - KNEE) / room).tanh()).min(CEILING).copysign(x)
}

/// Raise quiet speech toward `TARGET_DB`, then soft-limit. Returns the gain applied in dB (0.0 = left alone).
pub fn auto_level(samples_16k: &mut [f32]) -> f32 {
    if samples_16k.len() < 4 * FRAME {
        return 0.0;
    }
    let Some((loud, loud_mid, quiet_mid)) = half_levels(samples_16k) else { return 0.0 };
    let level = to_db(loud);
    if level >= BOOST_BELOW_DB || to_db(loud_mid) - to_db(quiet_mid) < SPEECH_DYNAMICS_DB {
        return 0.0;
    }
    let gain_db = (TARGET_DB - level).min(MAX_GAIN_DB);
    let k = 10f32.powf(gain_db / 20.0);
    for s in samples_16k.iter_mut() {
        *s = soft_limit(*s * k);
    }
    gain_db
}
