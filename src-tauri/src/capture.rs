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

/// What a stream error asks of the recorder.
#[derive(Debug, PartialEq)]
pub(crate) enum Reaction {
    /// The device is gone.
    Lost,
    /// The stream must be rebuilt: macOS reports `StreamInvalidated` when the
    /// device changes sample rate (AirPods do when their mic turns on), and the
    /// device is still there.
    Reopen,
    /// `DeviceChanged` means cpal rerouted the default stream and it keeps running.
    Ignore,
}

pub(crate) fn react(kind: cpal::ErrorKind) -> Reaction {
    match kind {
        cpal::ErrorKind::DeviceNotAvailable => Reaction::Lost,
        cpal::ErrorKind::StreamInvalidated => Reaction::Reopen,
        _ => Reaction::Ignore,
    }
}

/// A stream that keeps invalidating itself is a broken device: give up after this many reopens.
const MAX_REOPENS: u8 = 5;

#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Idle,
    Reopen,
    GiveUp,
}

/// What to do about the "rebuild me" flag; clears it.
pub(crate) fn next_step(flag: &AtomicBool, reopens: &mut u8) -> Step {
    if !flag.swap(false, Ordering::Relaxed) {
        return Step::Idle;
    }
    if *reopens >= MAX_REOPENS {
        return Step::GiveUp;
    }
    *reopens += 1;
    Step::Reopen
}

/// Everything recorded so far as one 16 kHz mono run: the earlier streams
/// (already converted) followed by the current one, whatever its rate. With no
/// earlier stream the current one passes through untouched.
pub(crate) fn join_segments(mut earlier: Vec<f32>, current: Vec<f32>, channels: u16, rate: u32) -> (Vec<f32>, u16, u32) {
    if earlier.is_empty() {
        return (current, channels, rate);
    }
    earlier.extend(voozi_core::audio::to_16k_mono(&current, channels, rate));
    (earlier, 1, 16_000)
}

/// Level of one interleaved chunk, measured on the summed mono signal like the
/// recording itself, so a multi-capsule mic in a call still moves the bars.
pub(crate) fn chunk_level(chunk: &[f32], channels: u16) -> f32 {
    voozi_core::audio::rms(&voozi_core::audio::downmix(chunk, channels))
}

/// Input devices for the Settings picker.
#[derive(Debug, serde::Serialize)]
pub struct MicList {
    pub default: Option<String>,
    pub names: Vec<String>,
}

fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|d| d.name().to_string())
}

/// Assemble the list from what the host reported. A failed enumeration is an
/// error (release builds abort on panic, so nothing here may rely on catching one);
/// a device that will not describe itself is skipped.
pub(crate) fn build_list<I: IntoIterator<Item = Option<String>>>(
    default: Option<String>,
    devices: Result<I, String>,
) -> Result<MicList, String> {
    Ok(MicList { default, names: devices?.into_iter().flatten().collect() })
}

/// Input devices for the Settings picker, in host order.
pub fn list_inputs() -> Result<MicList, String> {
    let host = cpal::default_host();
    let devices = host.input_devices().map(|ds| ds.map(|d| device_name(&d))).map_err(|e| e.to_string());
    build_list(host.default_input_device().as_ref().and_then(device_name), devices)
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
    /// Audio from streams that were replaced mid-recording, as 16 kHz mono.
    earlier: Vec<f32>,
    /// Set by the stream error callback when the stream must be rebuilt.
    invalid: Arc<AtomicBool>,
    reopens: u8,
    events: Option<Sender<MicEvent>>,
    wanted: Option<String>,
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder {
            stream: None,
            buf: Default::default(),
            channels: 1,
            rate: 16_000,
            earlier: Vec::new(),
            invalid: Default::default(),
            reopens: 0,
            events: None,
            wanted: None,
        }
    }
}

impl Recorder {
    /// Start recording from the `wanted` input (the default when `None`, or when
    /// the wanted one is not found); mic levels go to `events` at 20 Hz, and
    /// `Lost` once if the device disappears (what was captured stays in the buffer).
    pub fn start(&mut self, events: Sender<MicEvent>, wanted: Option<&str>) -> anyhow::Result<Opened> {
        self.stream = None;
        self.buf.lock().unwrap().clear();
        self.earlier.clear();
        self.invalid.store(false, Ordering::Relaxed);
        self.reopens = 0;
        self.events = Some(events);
        self.wanted = wanted.map(str::to_string);
        self.open()
    }

    /// Rebuild the stream when the device changed its sample rate mid-recording:
    /// what was captured is kept and recording goes on. Call often (every tick).
    pub fn reopen_if_needed(&mut self) {
        if self.stream.is_none() {
            return;
        }
        match next_step(&self.invalid, &mut self.reopens) {
            Step::Idle => {}
            Step::Reopen => {
                // Drop the old stream first so no late callback adds old-format samples after the take.
                self.stream = None;
                let old = std::mem::take(&mut *self.buf.lock().unwrap());
                self.earlier.extend(voozi_core::audio::to_16k_mono(&old, self.channels, self.rate));
                if let Err(e) = self.open() {
                    eprintln!("microphone reopen failed: {e}");
                    self.lost();
                }
            }
            Step::GiveUp => self.lost(),
        }
    }

    fn lost(&mut self) {
        self.stream = None;
        if let Some(tx) = &self.events {
            let _ = tx.send(MicEvent::Lost);
        }
    }

    fn open(&mut self) -> anyhow::Result<Opened> {
        let events = self.events.clone().context("recorder not started")?;
        let wanted = self.wanted.clone();
        let wanted = wanted.as_deref();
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
        let invalid = self.invalid.clone();
        let err = move |e: cpal::Error| {
            eprintln!("microphone stream error: {e}");
            match react(e.kind()) {
                Reaction::Lost => {
                    if !lost_sent.swap(true, Ordering::Relaxed) {
                        let _ = events.send(MicEvent::Lost);
                    }
                }
                Reaction::Reopen => invalid.store(true, Ordering::Relaxed),
                Reaction::Ignore => {}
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
        let current = std::mem::take(&mut *self.buf.lock().unwrap());
        join_segments(std::mem::take(&mut self.earlier), current, self.channels, self.rate)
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
        assert_eq!(react(cpal::ErrorKind::DeviceNotAvailable), Reaction::Lost);
        assert_eq!(react(cpal::ErrorKind::DeviceChanged), Reaction::Ignore);
        assert_eq!(react(cpal::ErrorKind::DeviceBusy), Reaction::Ignore);
    }

    #[test]
    fn a_sample_rate_change_reopens_instead_of_reporting_a_disconnect() {
        assert_eq!(react(cpal::ErrorKind::StreamInvalidated), Reaction::Reopen);
    }

    #[test]
    fn reopens_are_capped_and_the_flag_is_cleared() {
        let flag = AtomicBool::new(false);
        let mut n = 0;
        assert_eq!(next_step(&flag, &mut n), Step::Idle);
        for _ in 0..MAX_REOPENS {
            flag.store(true, Ordering::Relaxed);
            assert_eq!(next_step(&flag, &mut n), Step::Reopen);
            assert_eq!(next_step(&flag, &mut n), Step::Idle);
        }
        flag.store(true, Ordering::Relaxed);
        assert_eq!(next_step(&flag, &mut n), Step::GiveUp);
    }

    #[test]
    fn audio_from_before_a_rate_change_is_kept_and_joined() {
        // One second at 16 kHz mono before the change, 0.5 s at 48 kHz stereo after.
        let before = vec![0.1f32; 16_000];
        let after = vec![0.2f32; 48_000]; // 24000 frames x 2 ch = 0.5 s
        let (joined, ch, rate) = join_segments(before.clone(), after, 2, 48_000);
        assert_eq!((ch, rate), (1, 16_000));
        assert_eq!(joined.len(), 16_000 + 8_000);
        assert_eq!(&joined[..16_000], &before[..]);
        // No earlier stream: the current one is untouched.
        let (same, ch, rate) = join_segments(Vec::new(), vec![0.3; 10], 2, 48_000);
        assert_eq!((same.len(), ch, rate), (10, 2, 48_000));
    }

    #[test]
    fn a_failed_enumeration_is_an_error_not_an_empty_list() {
        let failed: Result<Vec<Option<String>>, String> = Err("host unavailable".into());
        assert_eq!(build_list(None, failed).unwrap_err(), "host unavailable");
        let ok = build_list(Some("A".into()), Ok(vec![Some("A".into()), None, Some("B".into())])).unwrap();
        assert_eq!(ok.names, vec!["A", "B"]);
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
