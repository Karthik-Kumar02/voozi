//! Microphone capture with cpal. Lives on the controller thread (cpal streams
//! are not Send on every OS).
use anyhow::Context;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LEVEL_EVERY: Duration = Duration::from_millis(50);

/// What the capture callbacks report to the controller.
pub enum MicEvent {
    /// Mic level (0..1) after the channel downmix, about 20 times a second.
    Level(f32),
    /// The input device went away mid-recording.
    Lost,
}

/// True when the device is gone. `DeviceChanged` means cpal rerouted the
/// default stream and it keeps running, so it is not a loss.
pub(crate) fn is_lost(kind: cpal::ErrorKind) -> bool {
    matches!(kind, cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated)
}

/// Level of one interleaved chunk, measured on the summed mono signal like the
/// recording itself, so a multi-capsule mic in a call still moves the bars.
pub(crate) fn chunk_level(chunk: &[f32], channels: u16) -> f32 {
    voozi_core::audio::rms(&voozi_core::audio::downmix(chunk, channels))
}

pub struct Recorder {
    stream: Option<cpal::Stream>,
    buf: Arc<Mutex<Vec<f32>>>,
    channels: u16,
    rate: u32,
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder { stream: None, buf: Default::default(), channels: 1, rate: 16_000 }
    }
}

impl Recorder {
    /// Start recording from the default input; mic levels go to `events` at 20 Hz,
    /// and `Lost` once if the device disappears (what was captured stays in the buffer).
    pub fn start(&mut self, events: Sender<MicEvent>) -> anyhow::Result<()> {
        self.stream = None;
        let device = cpal::default_host().default_input_device().context("no microphone found")?;
        let supported = device.default_input_config().context("microphone unavailable")?;
        self.channels = supported.channels();
        self.rate = supported.sample_rate();
        self.buf.lock().unwrap().clear();
        let buf = self.buf.clone();
        let channels = self.channels;
        let level_tx = events.clone();
        let mut chunk: Vec<f32> = Vec::new();
        let mut last = Instant::now();
        let mut push = move |samples: &mut dyn Iterator<Item = f32>| {
            let start = chunk.len();
            chunk.extend(samples);
            buf.lock().unwrap().extend_from_slice(&chunk[start..]);
            if last.elapsed() >= LEVEL_EVERY {
                let _ = level_tx.send(MicEvent::Level(chunk_level(&chunk, channels)));
                chunk.clear();
                last = Instant::now();
            }
        };
        // Runs on a cpal thread: no lock, and an unbounded send never blocks.
        let lost_sent = AtomicBool::new(false);
        let err = move |e: cpal::Error| {
            eprintln!("microphone stream error: {e}");
            if is_lost(e.kind()) && !lost_sent.swap(true, Ordering::Relaxed) {
                let _ = events.send(MicEvent::Lost);
            }
        };
        let config = supported.config();
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => {
                device.build_input_stream::<f32, _, _>(config, move |d, _| push(&mut d.iter().copied()), err, None)
            }
            cpal::SampleFormat::I16 => device.build_input_stream::<i16, _, _>(
                config,
                move |d, _| push(&mut d.iter().map(|s| *s as f32 / 32768.0)),
                err,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_input_stream::<u16, _, _>(
                config,
                move |d, _| push(&mut d.iter().map(|s| (*s as f32 - 32768.0) / 32768.0)),
                err,
                None,
            ),
            other => anyhow::bail!("unsupported microphone format {other:?}"),
        }
        .context("could not open the microphone")?;
        stream.play().context("could not start the microphone")?;
        self.stream = Some(stream);
        Ok(())
    }

    /// Stop and return (samples, channels, rate).
    pub fn stop(&mut self) -> (Vec<f32>, u16, u32) {
        self.stream = None;
        (std::mem::take(&mut *self.buf.lock().unwrap()), self.channels, self.rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_is_taken_after_the_downmix() {
        let one = [0.01f32, -0.01, 0.01, -0.01];
        let three: Vec<f32> = one.iter().flat_map(|s| [*s, *s, *s]).collect();
        assert!((chunk_level(&three, 3) - 0.03).abs() < 1e-6);
    }

    #[test]
    fn only_a_gone_device_counts_as_lost() {
        assert!(is_lost(cpal::ErrorKind::DeviceNotAvailable));
        assert!(is_lost(cpal::ErrorKind::StreamInvalidated));
        assert!(!is_lost(cpal::ErrorKind::DeviceChanged));
        assert!(!is_lost(cpal::ErrorKind::DeviceBusy));
    }
}
