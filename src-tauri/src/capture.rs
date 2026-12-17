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

/// Input devices for the Settings picker.
#[derive(serde::Serialize)]
pub struct MicList {
    pub default: Option<String>,
    pub names: Vec<String>,
}

fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|d| d.name().to_string())
}

/// Names of the input devices in host order; a device that will not describe
/// itself is skipped and a failed enumeration gives an empty list.
pub fn list_inputs() -> MicList {
    let host = cpal::default_host();
    MicList {
        default: host.default_input_device().as_ref().and_then(device_name),
        names: host.input_devices().map(|ds| ds.filter_map(|d| device_name(&d)).collect()).unwrap_or_default(),
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Choice {
    Default,
    Index(usize),
    Missing,
}

/// Which input to open: the default when nothing is wanted, else the first exact name match.
pub(crate) fn choose(names: &[String], wanted: Option<&str>) -> Choice {
    match wanted {
        None => Choice::Default,
        Some(w) => names.iter().position(|n| n == w).map_or(Choice::Missing, Choice::Index),
    }
}

/// The device that was opened; `missing` is the wanted name when it was not found.
pub struct Opened {
    pub using: String,
    pub missing: Option<String>,
}

/// The "not found" message, once per missing mic until it is found again.
pub(crate) fn notice_once(warned: &mut Option<String>, opened: &Opened) -> Option<String> {
    let Some(n) = &opened.missing else {
        *warned = None;
        return None;
    };
    if warned.as_ref() == Some(n) {
        return None;
    }
    *warned = Some(n.clone());
    Some(format!("{n} not found, using {}.", opened.using))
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
    /// Start recording from the `wanted` input (the default when `None`, or when
    /// the wanted one is not found); mic levels go to `events` at 20 Hz, and
    /// `Lost` once if the device disappears (what was captured stays in the buffer).
    pub fn start(&mut self, events: Sender<MicEvent>, wanted: Option<&str>) -> anyhow::Result<Opened> {
        self.stream = None;
        let host = cpal::default_host();
        let mut missing = None;
        let device = match wanted {
            None => host.default_input_device(),
            Some(w) => {
                let found: Vec<(String, cpal::Device)> = host
                    .input_devices()
                    .map(|ds| ds.filter_map(|d| device_name(&d).map(|n| (n, d))).collect())
                    .unwrap_or_default();
                let names: Vec<String> = found.iter().map(|(n, _)| n.clone()).collect();
                match choose(&names, wanted) {
                    Choice::Index(i) => found.into_iter().nth(i).map(|(_, d)| d),
                    _ => {
                        missing = Some(w.to_string());
                        host.default_input_device()
                    }
                }
            }
        }
        .context("no microphone found")?;
        let using = device_name(&device).unwrap_or_else(|| "microphone".into());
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
        Ok(Opened { using, missing })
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

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn choose_takes_the_first_match() {
        let n = names(&["MacBook Pro Microphone", "USB Mic", "USB Mic"]);
        assert_eq!(choose(&n, None), Choice::Default);
        assert_eq!(choose(&n, Some("USB Mic")), Choice::Index(1));
        assert_eq!(choose(&n, Some("iPhone Microphone")), Choice::Missing);
    }

    #[test]
    fn missing_mic_notice_shows_once_and_again_after_it_returns() {
        let gone = Opened { using: "MacBook Pro Microphone".into(), missing: Some("USB Mic".into()) };
        let back = Opened { using: "USB Mic".into(), missing: None };
        let mut w = None;
        assert_eq!(notice_once(&mut w, &gone).as_deref(), Some("USB Mic not found, using MacBook Pro Microphone."));
        assert_eq!(notice_once(&mut w, &gone), None);
        assert_eq!(notice_once(&mut w, &back), None);
        assert!(notice_once(&mut w, &gone).is_some());
    }
}
