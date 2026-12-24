//! One dictation: speech to text, cleanup, insertion, then watching the field
//! to learn from the user's corrections (spec s3, s4).
use crate::capture::{notice_once, MicEvent, Recorder};
use crate::gesture::{Action, Gesture, Input};
use crate::hotkey::HotkeyEvent;
use crate::observe::observe;
use crate::platform::{Caret, ClipboardSnapshot, PasteOutcome, Platform, insert_into, paste_over};
use serde_json::{Value, json};
use voozi_core::asr::Transcriber;
use voozi_core::audio::{auto_level, rms, speech_level_db, to_16k_mono};
use voozi_core::dictionary::Dictionary;
use voozi_core::flips::locate_fix;
use voozi_core::history::{History, HistoryItem};
use voozi_core::learning::{LearnEvent, learn, undo};
use voozi_core::pipeline::clean;
use voozi_core::providers::{CleanupProvider, Skip};
use voozi_core::settings::Settings;
use voozi_core::store;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Below this RMS the recording is treated as silence (Whisper invents text for silence).
const SILENCE_RMS: f32 = 0.002;

/// Speech level (dBFS) below which nothing was said, even after auto-leveling.
const QUIET_DB: f32 = -60.0;

pub const DIDNT_CATCH: &str = "Didn't catch that. Is your mic muted?";

pub const MIC_BLOCKED: &str = if cfg!(target_os = "macos") {
    "Voozi can't hear your microphone. Allow it in System Settings, Privacy & Security, Microphone."
} else {
    "Voozi can't hear your microphone. Check that it is connected and allowed in Privacy settings."
};

pub struct Deps {
    pub platform: Arc<dyn Platform>,
    pub asr: Arc<dyn Transcriber>,
    pub provider: Arc<dyn CleanupProvider>,
    pub dict: Arc<Mutex<Dictionary>>,
    pub history: Arc<Mutex<History>>,
    pub settings: Arc<Mutex<Settings>>,
    /// Where dictionary.json and history.json are saved; None in tests.
    pub data_dir: Option<PathBuf>,
    pub poll: Duration,
    pub max_observe: Duration,
    /// Words learned this session, oldest first, so the Dictionary tab can undo them after the toast is gone.
    pub recent_learned: Arc<Mutex<Vec<LearnEvent>>>,
    pub swaps: Swaps,
}

/// A swap the pill offers for the last paste.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// The two words, in the script that was pasted.
    pub heard: String,
    pub meant: String,
    /// The pasted text, without the space `insert_into` may have put before it.
    pub pasted: String,
    pub corrected: String,
    /// Where the paste left the caret. None: never swap in place.
    pub caret: Option<Caret>,
}

#[derive(Default)]
pub struct Swaps {
    /// The one offer still open, keyed by its dictation's `at_ms`.
    pending: Mutex<Option<(i64, Offer)>>,
    /// `at_ms` of the last swapped dictation (0 = none): it teaches nothing.
    last: AtomicI64,
    /// Held while pasting: a swap and a new dictation share the clipboard.
    pasting: Arc<Mutex<()>>,
}

/// How many learned words stay undoable in the Dictionary tab.
const RECENT_LEARNED: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Inserted { text: String, skipped: Option<Skip>, at_ms: i64, element_id: u64, offer: Option<Offer> },
    Copied { text: String },
    Blocked { text: String },
    SecureInput { text: String },
    Empty,
    /// Audio arrived but nothing speech-like came out of it.
    Quiet,
    Failed { message: String },
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Deps {
    pub(crate) fn save_dict(&self) {
        if let Some(dir) = &self.data_dir {
            let d = self.dict.lock().unwrap().clone();
            if let Err(e) = store::save(&dir.join("dictionary.json"), &d) {
                eprintln!("saving dictionary: {e:#}");
            }
        }
    }

    /// Keeps the events the toast shows (not hint-only ones), the last `RECENT_LEARNED`.
    pub(crate) fn remember_learned(&self, events: &[LearnEvent]) {
        let mut r = self.recent_learned.lock().unwrap();
        r.extend(events.iter().filter(|e| !matches!(e, LearnEvent::HintOnly { .. })).cloned());
        let extra = r.len().saturating_sub(RECENT_LEARNED);
        r.drain(..extra);
    }

    /// Newest first.
    pub(crate) fn recent_learned(&self) -> Vec<LearnEvent> {
        self.recent_learned.lock().unwrap().iter().rev().cloned().collect()
    }

    pub(crate) fn undo_learned(&self, event: &LearnEvent) {
        undo(&mut self.dict.lock().unwrap(), event);
        self.save_dict();
        self.recent_learned.lock().unwrap().retain(|e| e != event);
    }

    pub(crate) fn store_offer(&self, at_ms: i64, offer: Offer) {
        *self.swaps.pending.lock().unwrap() = Some((at_ms, offer));
    }

    pub(crate) fn drop_offer(&self) {
        self.swaps.pending.lock().unwrap().take();
    }

    /// Replace the doubted word where it was pasted, or copy the fixed text when
    /// that place cannot be proven unchanged: "swapped", "copied" or "gone".
    pub(crate) fn swap(&self, id: i64) -> &'static str {
        let Some((_, offer)) = self.swaps.pending.lock().unwrap().take_if(|(at, _)| *at == id) else {
            return "gone";
        };
        // Set first: the watcher must not learn from the text changing under it.
        self.swaps.last.store(id, Ordering::SeqCst);
        let _pasting = self.swaps.pasting.lock().unwrap_or_else(|e| e.into_inner());
        let platform = self.platform.as_ref();
        if let Some(caret) = offer.caret
            && !platform.secure_input()
        {
            let was = platform.focused_field().map(|f| f.value).unwrap_or_default();
            if platform.select_before_caret(caret, &offer.pasted)
                && paste_over(platform, caret, &offer.pasted, &offer.corrected, &was)
            {
                return "swapped";
            }
        }
        platform.restore_clipboard(ClipboardSnapshot::Text(offer.corrected));
        "copied"
    }

    pub(crate) fn save_history(&self) {
        if let Some(dir) = &self.data_dir {
            let h = self.history.lock().unwrap().clone();
            if let Err(e) = store::save(&dir.join("history.json"), &h) {
                eprintln!("saving history: {e:#}");
            }
        }
    }
}

/// Speech to inserted text.
pub async fn process(deps: &Deps, mut samples_16k: Vec<f32>) -> Outcome {
    // A real microphone always has some noise; exact zeros mean the OS is
    // withholding audio (permission denied on macOS).
    if !samples_16k.is_empty() && samples_16k.iter().all(|s| *s == 0.0) {
        return Outcome::Failed { message: MIC_BLOCKED.into() };
    }
    if samples_16k.is_empty() {
        return Outcome::Empty;
    }
    let gain = auto_level(&mut samples_16k);
    eprintln!("level: speech {:.0} dB after {:.0} dB gain", speech_level_db(&samples_16k), gain);
    if speech_level_db(&samples_16k) < QUIET_DB || rms(&samples_16k) < SILENCE_RMS {
        return Outcome::Quiet;
    }
    let settings = deps.settings.lock().unwrap().clone();
    let asr = deps.asr.clone();
    let audio_ms = samples_16k.len() / 16;
    let t = Instant::now();
    let heard = match tokio::task::spawn_blocking(move || asr.hear(&samples_16k, settings.language)).await {
        Ok(Ok(h)) => h,
        Ok(Err(e)) => return Outcome::Failed { message: format!("Speech recognition failed: {e}") },
        Err(e) => return Outcome::Failed { message: format!("Speech recognition failed: {e}") },
    };
    let asr_ms = t.elapsed().as_millis();
    let raw = heard.text.trim().to_string();
    if raw.is_empty() {
        return Outcome::Quiet;
    }
    let dict = deps.dict.lock().unwrap().clone();
    // Read once, before cleanup: it picks the punctuation profile and goes into history. A failure
    // means the default profile, never a lost dictation.
    let platform = deps.platform.clone();
    let app = tokio::task::spawn_blocking(move || platform.frontmost_app()).await.unwrap_or(None);
    let profile = settings.punctuation_for(app.as_deref());
    let t = Instant::now();
    let cleaned = clean(&raw, &dict, settings.language, profile, deps.provider.as_ref()).await;
    let clean_ms = t.elapsed().as_millis();
    if !cleaned.used_words.is_empty() {
        let now = now_ms() / 1000;
        let mut d = deps.dict.lock().unwrap();
        for w in &cleaned.used_words {
            d.record_use(w, now);
        }
        drop(d);
        deps.save_dict();
    }

    let fix = heard.ask.as_ref().and_then(|ask| locate_fix(&cleaned.text, &raw, ask));
    let platform = deps.platform.clone();
    let text = cleaned.text.clone();
    let pasting = deps.swaps.pasting.clone();
    let offering = fix.is_some();
    let t = Instant::now();
    let (pasted, field, caret) = tokio::task::spawn_blocking(move || {
        let _pasting = pasting.lock().unwrap_or_else(|e| e.into_inner());
        let (pasted, field) = insert_into(platform.as_ref(), &text);
        // Only an offer needs the caret, read while the paste is the last thing that happened.
        let caret = field.as_ref().filter(|_| offering && pasted == PasteOutcome::Pasted).and_then(|f| {
            platform.caret().filter(|c| c.element_id == f.element_id)
        });
        (pasted, field, caret)
    })
    .await
    .unwrap_or((PasteOutcome::Copied, None, None));
    // Stage times only, never the transcript.
    eprintln!(
        "timing: audio {audio_ms} ms, asr {asr_ms} ms, cleanup {clean_ms} ms{}, insert {} ms, words {}",
        if cleaned.skipped.is_some() { " (skipped)" } else { "" },
        t.elapsed().as_millis(),
        raw.split_whitespace().count()
    );

    let at_ms = now_ms();
    if settings.keep_history {
        deps.history.lock().unwrap().push(HistoryItem {
            at_ms,
            raw,
            cleaned: cleaned.text.clone(),
            final_text: None,
            app,
        });
        deps.save_history();
    }
    let text = cleaned.text;
    match (pasted, field) {
        (PasteOutcome::Pasted, Some(f)) => {
            let offer = fix.map(|fix| Offer {
                heard: fix.heard,
                meant: fix.meant,
                pasted: text.clone(),
                corrected: fix.corrected,
                caret,
            });
            Outcome::Inserted { text, skipped: cleaned.skipped, at_ms, element_id: f.element_id, offer }
        }
        (PasteOutcome::Blocked, _) => Outcome::Blocked { text },
        (PasteOutcome::SecureInput, _) => Outcome::SecureInput { text },
        _ => Outcome::Copied { text },
    }
}

/// The part of `final_text` that replaced `inserted`, judged against the
/// field right after the paste. None when the user edited outside it.
fn inserted_region<'a>(baseline: &str, final_text: &'a str, inserted: &str) -> Option<&'a str> {
    let pos = baseline.rfind(inserted)?;
    let (prefix, suffix) = (&baseline[..pos], &baseline[pos + inserted.len()..]);
    final_text.strip_prefix(prefix)?.strip_suffix(suffix)
}

/// Watch the field after an insertion and learn from the user's edits.
pub async fn learn_after(
    deps: &Deps,
    inserted: String,
    at_ms: i64,
    element_id: u64,
    cancel: Arc<AtomicBool>,
    enter: Receiver<()>,
) -> Vec<LearnEvent> {
    let settings = deps.settings.lock().unwrap().clone();
    if !settings.learn_from_corrections && !settings.keep_history {
        return vec![];
    }
    let platform = deps.platform.clone();
    let (poll, max) = (deps.poll, deps.max_observe);
    let seen = tokio::task::spawn_blocking(move || {
        // The field right after the paste is the baseline the edits are compared to.
        let baseline =
            platform.focused_field().filter(|f| f.element_id == element_id && !f.value.is_empty())?.value;
        let last = observe(platform.as_ref(), element_id, &cancel, &enter, poll, max)?;
        Some((baseline, last))
    })
    .await
    .ok()
    .flatten();
    let Some((baseline, last)) = seen else { return vec![] };
    if deps.swaps.last.load(Ordering::SeqCst) == at_ms {
        return vec![];
    }

    let inserted = inserted.trim();
    let mut events = vec![];
    if let Some(region) = inserted_region(&baseline, &last, inserted) {
        if settings.keep_history {
            deps.history.lock().unwrap().set_final(at_ms, region.trim().to_string());
            deps.save_history();
        }
        if settings.learn_from_corrections {
            events = learn(&mut deps.dict.lock().unwrap(), inserted, region, now_ms() / 1000);
            if !events.is_empty() {
                deps.save_dict();
                deps.remember_learned(&events);
            }
        }
    }
    events
}

/// Emits a Tauri event (name, payload); a plain function so the flow stays testable.
pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// What the pill says once the text is pasted. The Swap question would cover a notice, so with
/// one to show there is no offer.
fn after_paste(skipped: Option<Skip>, paused: bool, notice: Option<&str>, offer: Option<Offer>) -> (Option<&str>, Option<Offer>) {
    let message = match skipped {
        Some(_) if paused => Some("Cleanup paused, typing raw text"),
        Some(why) => Some(why.message()),
        None => notice,
    };
    (message, offer.filter(|_| message.is_none()))
}

fn overlay(emit: &Emit, state: &str, message: Option<&str>) {
    emit("overlay-state", json!({ "state": state, "message": message }));
}

/// Wires hotkey events to recording, processing, insertion and learning.
pub struct Controller;

impl Controller {
    /// Runs on its own thread for the life of the app. `warm` is false until the
    /// local model has loaded once. `rt` runs the async pipeline.
    pub fn spawn(
        deps: Arc<Deps>,
        hotkeys: Receiver<HotkeyEvent>,
        emit: Emit,
        warm: Arc<AtomicBool>,
        rt: tokio::runtime::Handle,
    ) {
        let (level_tx, level_rx) = channel::<MicEvent>();
        let level_emit = emit.clone();
        std::thread::spawn(move || {
            for ev in level_rx {
                match ev {
                    MicEvent::Level(level) => {
                        level_emit("overlay-state", json!({ "state": "recording", "level": level }))
                    }
                    MicEvent::Lost => {
                        level_emit("overlay-state", json!({ "state": "error", "message": "Mic disconnected" }))
                    }
                }
            }
        });
        std::thread::Builder::new()
            .name("dictation".into())
            .spawn(move || run(deps, hotkeys, emit, warm, rt, level_tx))
            .expect("spawn dictation thread");
    }
}

fn run(
    deps: Arc<Deps>,
    hotkeys: Receiver<HotkeyEvent>,
    emit: Emit,
    warm: Arc<AtomicBool>,
    rt: tokio::runtime::Handle,
    level_tx: Sender<MicEvent>,
) {
    let mut gesture = Gesture::default();
    let mut recorder = Recorder::default();
    // The mic last reported missing, so the notice shows once per absence.
    let mut warned: Option<String> = None;
    // The missing-mic notice of the recording in progress, shown when it ends.
    let mut notice: Option<String> = None;
    // The observation of the previous dictation: its cancel flag and Enter line.
    type Watching = Arc<Mutex<Option<(Arc<AtomicBool>, Sender<()>)>>>;
    let watching: Watching = Default::default();
    // One dictation is processed at a time, in order.
    let pipeline = Arc::new(tokio::sync::Mutex::new(()));
    // Counts recordings started; a dictation that finishes after a newer one began skips observing.
    let starts = Arc::new(std::sync::atomic::AtomicU64::new(0));
    loop {
        recorder.reopen_if_needed();
        let input = match hotkeys.recv_timeout(Duration::from_millis(100)) {
            Ok(HotkeyEvent::Down) => Input::Down(Instant::now()),
            Ok(HotkeyEvent::Up) => Input::Up(Instant::now()),
            Ok(HotkeyEvent::Esc) => Input::Esc,
            Ok(HotkeyEvent::Enter) => {
                if let Some((_, tx)) = watching.lock().unwrap().as_ref() {
                    let _ = tx.send(());
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Input::Tick(Instant::now()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        };
        match gesture.feed(input) {
            Action::None => {}
            Action::Start => {
                starts.fetch_add(1, Ordering::SeqCst);
                // The pill is about to show the recording: the old Swap is over.
                deps.drop_offer();
                if let Some((cancel, _)) = watching.lock().unwrap().take() {
                    cancel.store(true, Ordering::SeqCst);
                }
                let wanted = deps.settings.lock().unwrap().mic.clone();
                notice = None;
                match recorder.start(level_tx.clone(), wanted.as_deref()) {
                    Ok(opened) => {
                        notice = notice_once(&mut warned, &opened);
                        overlay(&emit, "recording", None)
                    }
                    Err(e) => overlay(&emit, "error", Some(&format!("{e}"))),
                }
            }
            Action::Cancel => {
                recorder.stop();
                overlay(&emit, "hidden", None);
            }
            Action::Stop => {
                let (samples, channels, rate) = recorder.stop();
                let released = Instant::now();
                let notice = notice.take();
                let mine = starts.load(Ordering::SeqCst);
                let (deps, emit, warm, watching, pipeline, starts) =
                    (deps.clone(), emit.clone(), warm.clone(), watching.clone(), pipeline.clone(), starts.clone());
                rt.spawn(async move {
                    // ponytail: notice lost if that dictation ends with another message; the Settings row still shows "(not connected)"
                    let _turn = pipeline.lock().await;
                    let state = if warm.load(Ordering::SeqCst) { "processing" } else { "warming" };
                    overlay(&emit, state, None);
                    let samples = to_16k_mono(&samples, channels, rate);
                    eprintln!("timing: release to asr start {} ms", released.elapsed().as_millis());
                    let outcome = process(&deps, samples).await;
                    eprintln!("timing: release to done {} ms", released.elapsed().as_millis());
                    warm.store(true, Ordering::SeqCst);
                    let (at_ms, element_id, text, offer) = match outcome {
                        Outcome::Inserted { text, skipped, at_ms, element_id, offer } => {
                            let (message, offer) = after_paste(skipped, deps.provider.paused(), notice.as_deref(), offer);
                            overlay(&emit, if message.is_some() { "error" } else { "hidden" }, message);
                            (at_ms, element_id, text, offer)
                        }
                        Outcome::Copied { .. } => return overlay(&emit, "error", Some("Copied, paste it anywhere")),
                        Outcome::Blocked { .. } => {
                            return overlay(&emit, "error", Some("Can't type into password fields"));
                        }
                        Outcome::SecureInput { .. } => {
                            return overlay(&emit, "error", Some("Another app is blocking typing (Secure Input). Text copied."));
                        }
                        Outcome::Empty => {
                            return match &notice {
                                Some(n) => overlay(&emit, "error", Some(n)),
                                None => overlay(&emit, "hidden", None),
                            };
                        }
                        Outcome::Quiet => return overlay(&emit, "error", Some(DIDNT_CATCH)),
                        Outcome::Failed { message } => return overlay(&emit, "error", Some(&message)),
                    };
                    drop(_turn);
                    if starts.load(Ordering::SeqCst) != mine {
                        return;
                    }
                    if let Some(offer) = offer {
                        let ask = json!({ "id": at_ms, "heard": offer.heard, "meant": offer.meant });
                        deps.store_offer(at_ms, offer);
                        emit("swap_offer", ask);
                    }
                    let cancel = Arc::new(AtomicBool::new(false));
                    let (enter_tx, enter_rx) = channel();
                    *watching.lock().unwrap() = Some((cancel.clone(), enter_tx));
                    let events = learn_after(&deps, text, at_ms, element_id, cancel, enter_rx).await;
                    if !events.is_empty() {
                        emit("learned", json!({ "events": events }));
                    }
                });
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::platform::fake::FakePlatform;
    use crate::engine::SwitchProvider;
    use crate::local_engine::{Candidate, LocalEngine, Running};
    use crate::platform::{Caret, ClipboardSnapshot, FieldText};
    use voozi_core::asr::Heard;
    use voozi_core::flips::Ask;
    use async_trait::async_trait;
    use voozi_core::audio::{SILENT_DB, speech_level_db};
    use voozi_core::providers::{OllamaProvider, Skip};
    use voozi_core::settings::{Language, LocalEngineKind, Punctuation};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    pub(crate) struct FakeAsr(pub &'static str);
    impl Transcriber for FakeAsr {
        fn transcribe(&self, _s: &[f32], _l: Language) -> anyhow::Result<String> {
            Ok(self.0.into())
        }
    }

    pub(crate) struct Echo;
    #[async_trait]
    impl CleanupProvider for Echo {
        fn base_timeout(&self) -> Duration {
            Duration::from_millis(200)
        }
        async fn clean(&self, _s: &str, text: &str) -> anyhow::Result<String> {
            Ok(text.into())
        }
    }

    struct Down;
    #[async_trait]
    impl CleanupProvider for Down {
        fn base_timeout(&self) -> Duration {
            Duration::from_millis(200)
        }
        async fn clean(&self, _s: &str, _t: &str) -> anyhow::Result<String> {
            anyhow::bail!("connection refused")
        }
    }

    fn field(v: &str, id: u64) -> Option<FieldText> {
        Some(FieldText { value: v.into(), is_password: false, element_id: id })
    }

    pub(crate) fn deps(p: Arc<FakePlatform>, asr: &'static str, provider: Arc<dyn CleanupProvider>) -> Deps {
        Deps {
            platform: p,
            asr: Arc::new(FakeAsr(asr)),
            provider,
            dict: Default::default(),
            history: Default::default(),
            settings: Default::default(),
            data_dir: None,
            poll: Duration::from_millis(5),
            max_observe: Duration::from_secs(2),
            recent_learned: Default::default(),
            swaps: Default::default(),
        }
    }

    struct LevelAsr(Arc<Mutex<f32>>);
    impl Transcriber for LevelAsr {
        fn transcribe(&self, s: &[f32], _l: Language) -> anyhow::Result<String> {
            *self.0.lock().unwrap() = speech_level_db(s);
            Ok("hello there".into())
        }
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

    #[tokio::test]
    async fn call_level_speech_is_boosted_before_whisper() {
        // in-call summed level from the spec's probe
        let seen = Arc::new(Mutex::new(SILENT_DB));
        let p = Arc::new(FakePlatform::new(vec![field("", 1)]));
        let d = Deps { asr: Arc::new(LevelAsr(seen.clone())), ..deps(p, "", Arc::new(Echo)) };
        assert!(matches!(process(&d, bursts(-53.0)).await, Outcome::Inserted { .. }));
        assert!(*seen.lock().unwrap() > -24.0);
    }

    #[tokio::test]
    async fn empty_whisper_result_is_quiet() {
        let d = deps(Arc::new(FakePlatform::new(vec![field("", 1)])), "", Arc::new(Echo));
        assert_eq!(process(&d, speech()).await, Outcome::Quiet);
    }

    #[tokio::test]
    async fn steady_quiet_noise_is_quiet() {
        let d = deps(Arc::new(FakePlatform::new(vec![field("", 1)])), "invented words", Arc::new(Echo));
        assert_eq!(process(&d, hiss(-70.0)).await, Outcome::Quiet);
    }

    #[tokio::test]
    async fn noise_with_a_click_is_quiet() {
        let mut s = hiss(-70.0);
        let amp = 10f32.powf(-40.0 / 20.0) * 2f32.sqrt();
        for (i, x) in s[16_000..16_320].iter_mut().enumerate() {
            *x = amp * (2.0 * std::f32::consts::PI * 1_000.0 * i as f32 / 16_000.0).sin();
        }
        let d = deps(Arc::new(FakePlatform::new(vec![field("", 1)])), "invented words", Arc::new(Echo));
        assert_eq!(process(&d, s).await, Outcome::Quiet);
    }

    /// Loud enough to pass the silence gate.
    fn speech() -> Vec<f32> {
        (0..16_000).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect()
    }

    #[tokio::test]
    async fn app_rule_picks_the_profile() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1)]));
        let d = deps(p, "see you at 5", Arc::new(Echo));
        d.settings.lock().unwrap().punctuation_apps.insert("fakeapp".into(), Punctuation::Casual);
        assert!(matches!(process(&d, speech()).await, Outcome::Inserted { ref text, .. } if text == "See you at 5"));
        assert_eq!(d.history.lock().unwrap().items.back().unwrap().app.as_deref(), Some("FakeApp"));
        d.settings.lock().unwrap().punctuation_apps.clear();
        assert!(matches!(process(&d, speech()).await, Outcome::Inserted { ref text, .. } if text == "See you at 5."));
    }

    #[tokio::test]
    async fn a_failing_frontmost_app_does_not_lose_the_dictation() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1)]));
        p.fail_frontmost_app();
        let d = deps(p.clone(), "see you at 5", Arc::new(Echo));
        assert!(matches!(process(&d, speech()).await, Outcome::Inserted { .. }));
        assert_eq!(p.pastes(), ["See you at 5."]);
        assert_eq!(d.history.lock().unwrap().items.back().unwrap().app, None);
    }

    fn enter_now() -> std::sync::mpsc::Receiver<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(()).unwrap();
        rx
    }

    fn inserted(o: &Outcome) -> (i64, u64, String) {
        match o {
            Outcome::Inserted { text, at_ms, element_id, .. } => (*at_ms, *element_id, text.clone()),
            other => panic!("expected Inserted, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn correction_is_learned_and_used_next_time() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1), field("Ask kartik now.", 1), field("Ask kartik now.", 1), field("Ask Karthik now.", 1)]));
        let d = deps(p.clone(), "ask kartik now", Arc::new(Echo));
        let o = process(&d, speech()).await;
        let (at, id, text) = inserted(&o);
        let events = learn_after(&d, text, at, id, Arc::new(AtomicBool::new(false)), enter_now()).await;
        assert_eq!(events.len(), 1);
        assert_eq!(d.dict.lock().unwrap().get("Karthik").unwrap().heard_as, vec!["kartik"]);
        assert_eq!(d.history.lock().unwrap().items[0].final_text.as_deref(), Some("Ask Karthik now."));

        p.set_fields(vec![field("", 2)]);
        process(&d, speech()).await;
        assert_eq!(p.pastes()[1], "Ask Karthik now.");
    }

    #[tokio::test]
    async fn all_zero_audio_reports_blocked_microphone() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1)]));
        let d = deps(p.clone(), "anything", Arc::new(Echo));
        match process(&d, vec![0.0; 16_000]).await {
            Outcome::Failed { message } => assert!(message.contains("microphone"), "{message}"),
            other => panic!("expected Failed, got {other:?}"),
        }
        // Quiet but real input is still just silence.
        assert_eq!(process(&d, vec![0.0001; 16_000]).await, Outcome::Quiet);
    }

    #[tokio::test]
    async fn password_field_blocks_and_keeps_history() {
        let p = Arc::new(FakePlatform::new(vec![Some(FieldText { value: "".into(), is_password: true, element_id: 1 })]));
        let d = deps(p.clone(), "my secret note", Arc::new(Echo));
        assert_eq!(process(&d, speech()).await, Outcome::Blocked { text: "My secret note.".into() });
        assert_eq!(d.history.lock().unwrap().items[0].cleaned, "My secret note.");
        assert!(matches!(p.snapshot_clipboard(), ClipboardSnapshot::Text(t) if t == "My secret note."));
        assert!(p.pastes().is_empty());
    }

    #[tokio::test]
    async fn learned_words_stay_undoable() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1), field("Ask kartik now.", 1), field("Ask kartik now.", 1), field("Ask Karthik now.", 1)]));
        let d = deps(p.clone(), "ask kartik now", Arc::new(Echo));
        let (at, id, text) = inserted(&process(&d, speech()).await);
        let events = learn_after(&d, text, at, id, Arc::new(AtomicBool::new(false)), enter_now()).await;
        assert_eq!(events.len(), 1);
        assert_eq!(d.recent_learned(), events);

        d.undo_learned(&events[0]);
        assert!(d.recent_learned().is_empty());
        assert!(d.dict.lock().unwrap().get("Karthik").is_none());
    }

    #[test]
    fn recent_learned_keeps_the_last_ten_newest_first() {
        let d = deps(Arc::new(FakePlatform::new(vec![])), "", Arc::new(Echo));
        let ev = |k: usize| LearnEvent::Added { word: format!("w{k}"), heard: format!("h{k}") };
        d.remember_learned(&(0..12).map(ev).collect::<Vec<_>>());
        d.remember_learned(&[LearnEvent::HintOnly { word: "x".into(), heard: "y".into() }]);
        let recent = d.recent_learned();
        assert_eq!(recent.len(), 10);
        assert_eq!((recent[0].clone(), recent[9].clone()), (ev(11), ev(2)));
    }

    #[tokio::test]
    async fn secure_input_elsewhere_copies() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1)]));
        p.set_secure_input(true);
        let d = deps(p.clone(), "hello there", Arc::new(Echo));
        assert_eq!(process(&d, speech()).await, Outcome::SecureInput { text: "Hello there.".into() });
        assert!(matches!(p.snapshot_clipboard(), ClipboardSnapshot::Text(t) if t == "Hello there."));
    }

    #[tokio::test]
    async fn provider_down_inserts_raw_with_swaps() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1)]));
        let d = deps(p.clone(), "tell kartik", Arc::new(Down));
        d.dict.lock().unwrap().upsert_manual("Karthik", vec!["kartik".into()], None, 1);
        let o = process(&d, speech()).await;
        assert!(matches!(&o, Outcome::Inserted { text, skipped: Some(Skip::EngineError), .. } if text == "tell Karthik"));
    }

    /// The bundled engine's only step: answers "bundled", or fails to start.
    struct FakeBundled {
        ok: bool,
        starts: Arc<AtomicUsize>,
    }
    struct Says(&'static str);
    #[async_trait]
    impl CleanupProvider for Says {
        fn base_timeout(&self) -> Duration {
            Duration::from_millis(200)
        }
        async fn clean(&self, _s: &str, _t: &str) -> anyhow::Result<String> {
            Ok(self.0.into())
        }
    }
    #[async_trait]
    impl Candidate for FakeBundled {
        fn name(&self) -> &'static str {
            "fake"
        }
        async fn start(&self) -> anyhow::Result<Running> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            anyhow::ensure!(self.ok, "model missing");
            Ok(Running { provider: Arc::new(Says("bundled")), child: None })
        }
    }

    fn switch(kind: LocalEngineKind, ok: bool) -> (Arc<SwitchProvider>, Arc<AtomicUsize>) {
        let starts = Arc::new(AtomicUsize::new(0));
        let local = LocalEngine::new(vec![Box::new(FakeBundled { ok, starts: starts.clone() })]);
        let settings = Arc::new(Mutex::new(Settings { local_engine: kind, ..Default::default() }));
        (Arc::new(SwitchProvider { settings, local: Arc::new(Mutex::new(local)) }), starts)
    }

    #[tokio::test]
    async fn switch_provider_uses_local_engine_when_bundled() {
        let (sp, starts) = switch(LocalEngineKind::Bundled, true);
        let d = deps(Arc::new(FakePlatform::new(vec![field("", 1)])), "hello there", sp.clone());
        assert_eq!(inserted(&process(&d, speech()).await).2, "Bundled.");
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        assert!(!sp.paused());
    }

    #[tokio::test]
    async fn switch_provider_uses_ollama_for_upgraders() {
        let (sp, starts) = switch(LocalEngineKind::Ollama, true);
        assert_eq!(sp.base_timeout(), OllamaProvider::default().base_timeout());
        // Ollama may or may not run on this machine; either way the bundled engine never answers.
        let r = tokio::time::timeout(Duration::from_millis(500), sp.clean("s", "hello there")).await;
        assert!(!matches!(r, Ok(Ok(ref t)) if t == "bundled"));
        assert_eq!(starts.load(Ordering::SeqCst), 0);
        assert!(!sp.paused());
    }

    #[tokio::test]
    async fn switch_provider_reports_paused_when_no_engine_starts() {
        let (sp, _) = switch(LocalEngineKind::Bundled, false);
        let d = deps(Arc::new(FakePlatform::new(vec![field("", 1)])), "hello there", sp.clone());
        assert!(matches!(process(&d, speech()).await, Outcome::Inserted { skipped: Some(_), .. }));
        assert!(sp.paused());
    }

    #[tokio::test]
    async fn no_readable_field_learns_nothing() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1), None]));
        let mut d = deps(p.clone(), "ask kartik now", Arc::new(Echo));
        d.poll = Duration::from_millis(250);
        d.max_observe = Duration::from_secs(60);
        let (at, id, text) = inserted(&process(&d, speech()).await);
        let (_tx, rx) = std::sync::mpsc::channel();
        let t = Instant::now();
        assert!(learn_after(&d, text, at, id, Arc::new(AtomicBool::new(false)), rx).await.is_empty());
        assert!(t.elapsed() < Duration::from_secs(1));
        assert!(d.dict.lock().unwrap().entries.is_empty());
    }

    #[tokio::test]
    async fn next_dictation_ends_previous_observation() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1), field("Ask kartik now.", 1), field("Ask kartik now.", 1), field("Ask Karthik now.", 1)]));
        let d = deps(p.clone(), "ask kartik now", Arc::new(Echo));
        let (at, id, text) = inserted(&process(&d, speech()).await);
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            c2.store(true, Ordering::SeqCst);
        });
        let (_tx, rx) = std::sync::mpsc::channel();
        let t = Instant::now();
        let events = learn_after(&d, text, at, id, cancel, rx).await;
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!(events.len(), 1);
        assert!(d.dict.lock().unwrap().get("Karthik").is_some());
    }

    #[tokio::test]
    async fn learning_off_learns_nothing() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1), field("Ask kartik now.", 1), field("Ask kartik now.", 1), field("Ask Karthik now.", 1)]));
        let d = deps(p.clone(), "ask kartik now", Arc::new(Echo));
        d.settings.lock().unwrap().learn_from_corrections = false;
        let (at, id, text) = inserted(&process(&d, speech()).await);
        assert!(learn_after(&d, text, at, id, Arc::new(AtomicBool::new(false)), enter_now()).await.is_empty());
        assert!(d.dict.lock().unwrap().entries.is_empty());
    }

    #[tokio::test]
    async fn history_off_stores_nothing() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1), field("Ask kartik now.", 1), field("Ask kartik now.", 1), field("Ask Karthik now.", 1)]));
        let d = deps(p.clone(), "ask kartik now", Arc::new(Echo));
        d.settings.lock().unwrap().keep_history = false;
        let (at, id, text) = inserted(&process(&d, speech()).await);
        learn_after(&d, text, at, id, Arc::new(AtomicBool::new(false)), enter_now()).await;
        assert!(d.history.lock().unwrap().items.is_empty());
    }

    struct FakeHeard(Heard);
    impl Transcriber for FakeHeard {
        fn transcribe(&self, _s: &[f32], _l: Language) -> anyhow::Result<String> {
            Ok(self.0.text.clone())
        }
        fn hear(&self, _s: &[f32], _l: Language) -> anyhow::Result<Heard> {
            Ok(self.0.clone())
        }
    }

    /// Made up: "I will come tomorrow", with ने where नहीं was meant.
    const NE: &str = "मैं कल ने आऊँगा।";
    const NAHIN: &str = "मैं कल नहीं आऊँगा।";
    /// Already in the field: the emoji is two UTF-16 units, and a space gets added after it.
    const BEFORE: &str = "नोट 😀";

    fn heard(text: &str) -> Heard {
        Heard { text: text.into(), ask: Some(Ask { heard: "ने".into(), meant: "नहीं".into(), nth: 0 }) }
    }

    fn deps_heard(p: Arc<FakePlatform>, h: Heard) -> Deps {
        Deps { asr: Arc::new(FakeHeard(h)), ..deps(p, "", Arc::new(Echo)) }
    }

    /// A field that holds `BEFORE`, then the paste.
    fn swap_field() -> (Arc<FakePlatform>, Caret) {
        let after = format!("{BEFORE} {NE}");
        let p = Arc::new(FakePlatform::new(vec![field(BEFORE, 1), field(&after, 1)]));
        let caret = Caret { element_id: 1, offset: after.encode_utf16().count() };
        p.set_document(&after);
        p.set_caret(Some(caret));
        p.restore_clipboard(ClipboardSnapshot::Text("mine".into()));
        (p, caret)
    }

    async fn offered(d: &Deps) -> (i64, Offer) {
        match process(d, speech()).await {
            Outcome::Inserted { at_ms, offer: Some(o), .. } => (at_ms, o),
            other => panic!("expected an offer, got {other:?}"),
        }
    }

    fn clip(p: &FakePlatform) -> String {
        match p.snapshot_clipboard() {
            ClipboardSnapshot::Text(t) => t,
            other => panic!("expected text, got {other:?}"),
        }
    }

    /// Nothing typed over the user's text: the fix is on the clipboard.
    fn assert_copied(d: &Deps, p: &FakePlatform, at_ms: i64) {
        assert_eq!(d.swap(at_ms), "copied");
        assert_eq!(p.pastes(), [format!(" {NE}")]);
        assert_eq!(clip(p), NAHIN);
    }

    #[tokio::test]
    async fn swap_replaces_in_place_when_caret_is_still() {
        let (p, caret) = swap_field();
        let d = deps_heard(p.clone(), heard(NE));
        let (at, offer) = offered(&d).await;
        assert_eq!((offer.heard.as_str(), offer.meant.as_str()), ("ने", "नहीं"));
        assert_eq!((offer.pasted.as_str(), offer.corrected.as_str(), offer.caret), (NE, NAHIN, Some(caret)));
        d.store_offer(at, offer);
        assert_eq!(d.swap(at + 1), "gone");
        p.set_fields(vec![field(&format!("{BEFORE} {NE}"), 1), field(&format!("{BEFORE} {NAHIN}"), 1)]);
        assert_eq!(d.swap(at), "swapped");
        // The space before the text is not selected, so it stays.
        assert_eq!(p.selections(), [NE]);
        assert_eq!(p.pastes().last().unwrap(), NAHIN);
        assert_eq!(clip(&p), "mine", "the user's clipboard is back");
        assert_eq!(d.swap(at), "gone");
        assert_eq!(p.pastes().len(), 2);
    }

    #[tokio::test]
    async fn a_dropped_or_replaced_offer_does_nothing() {
        let (p, _) = swap_field();
        let d = deps_heard(p.clone(), heard(NE));
        let (at, offer) = offered(&d).await;
        d.store_offer(at, offer.clone());
        d.drop_offer();
        assert_eq!(d.swap(at), "gone");
        d.store_offer(at, offer.clone());
        d.store_offer(at + 1, offer);
        assert_eq!(d.swap(at), "gone");
        assert!(p.selections().is_empty());
        assert_eq!(clip(&p), "mine");
    }

    #[tokio::test]
    async fn swap_copies_when_caret_moved() {
        for moved in [Caret { element_id: 1, offset: 3 }, Caret { element_id: 2, offset: 22 }] {
            let (p, _) = swap_field();
            let d = deps_heard(p.clone(), heard(NE));
            let (at, offer) = offered(&d).await;
            d.store_offer(at, offer);
            p.set_caret(Some(moved));
            assert_copied(&d, &p, at);
            assert!(p.selections().is_empty());
        }
    }

    #[tokio::test]
    async fn swap_copies_when_caret_unknown() {
        let (p, caret) = swap_field();
        p.set_caret(None);
        let d = deps_heard(p.clone(), heard(NE));
        let (at, offer) = offered(&d).await;
        assert_eq!(offer.caret, None);
        d.store_offer(at, offer);
        p.set_caret(Some(caret));
        assert_copied(&d, &p, at);
    }

    /// The caret belongs to another element than the one pasted into.
    #[tokio::test]
    async fn swap_copies_when_focus_left_before_the_caret_read() {
        let (p, caret) = swap_field();
        p.set_caret(Some(Caret { element_id: 9, ..caret }));
        let d = deps_heard(p.clone(), heard(NE));
        assert_eq!(offered(&d).await.1.caret, None);
    }

    #[tokio::test]
    async fn swap_copies_when_selection_differs() {
        let (p, _) = swap_field();
        let d = deps_heard(p.clone(), heard(NE));
        let (at, offer) = offered(&d).await;
        d.store_offer(at, offer);
        p.set_document(&format!("{BEFORE} {NE}").replace("कल", "आज"));
        assert_copied(&d, &p, at);
        assert!(p.selections().is_empty());
    }

    #[tokio::test]
    async fn swap_copies_under_secure_input() {
        let (p, _) = swap_field();
        let d = deps_heard(p.clone(), heard(NE));
        let (at, offer) = offered(&d).await;
        d.store_offer(at, offer);
        p.set_secure_input(true);
        assert_copied(&d, &p, at);
        assert!(p.selections().is_empty());
    }

    #[tokio::test]
    async fn a_paste_that_fails_after_the_selection_puts_the_caret_back() {
        let (p, caret) = swap_field();
        let d = deps_heard(p.clone(), heard(NE));
        let (at, offer) = offered(&d).await;
        d.store_offer(at, offer);
        p.fail_paste();
        assert_copied(&d, &p, at);
        assert_eq!(p.selections(), [NE]);
        assert_eq!(p.placed(), [caret]);
    }

    #[tokio::test]
    async fn swap_says_copied_when_the_field_never_changes() {
        let (p, caret) = swap_field();
        let d = deps_heard(p.clone(), heard(NE));
        let (at, offer) = offered(&d).await;
        d.store_offer(at, offer);
        // The paste is sent, but the field keeps showing the old text.
        assert_eq!(d.swap(at), "copied");
        assert_eq!(p.pastes(), [format!(" {NE}"), NAHIN.to_string()]);
        assert_eq!(p.placed(), [caret], "nothing stays selected");
        assert_eq!(clip(&p), NAHIN, "a paste may still be on its way: not the old clipboard");
    }

    #[tokio::test]
    async fn swap_waits_for_a_late_field_but_not_for_ever() {
        for (reads, want, held) in [(10, "swapped", "mine"), (40, "copied", NAHIN)] {
            let (p, _) = swap_field();
            let d = deps_heard(p.clone(), heard(NE));
            let (at, offer) = offered(&d).await;
            d.store_offer(at, offer);
            let mut fields = vec![field(&format!("{BEFORE} {NE}"), 1); reads];
            fields.push(field(&format!("{BEFORE} {NAHIN}"), 1));
            p.set_fields(fields);
            assert_eq!(d.swap(at), want, "after {reads} reads");
            assert_eq!(clip(&p), held, "after {reads} reads");
        }
    }

    #[tokio::test]
    async fn swap_is_confirmed_by_the_caret_when_the_field_hides_its_text() {
        let (p, caret) = swap_field();
        let d = deps_heard(p.clone(), heard(NE));
        let (at, offer) = offered(&d).await;
        d.store_offer(at, offer);
        p.set_fields(vec![field("", 1)]);
        let offset = caret.offset - NE.encode_utf16().count() + NAHIN.encode_utf16().count();
        p.set_caret_after_paste(Caret { offset, ..caret });
        assert_eq!(d.swap(at), "swapped");
        assert_eq!(clip(&p), "mine");
    }

    #[test]
    fn the_swap_question_never_covers_a_notice() {
        let offer = Offer { heard: "a".into(), meant: "b".into(), pasted: "a".into(), corrected: "b".into(), caret: None };
        assert_eq!(after_paste(None, false, None, Some(offer.clone())), (None, Some(offer.clone())));
        for (skipped, paused, notice) in
            [(Some(Skip::TooSlow), false, None), (Some(Skip::EngineError), true, None), (None, false, Some("Mic not found"))]
        {
            let (message, kept) = after_paste(skipped, paused, notice, Some(offer.clone()));
            assert!(message.is_some() && kept.is_none(), "{skipped:?} {notice:?}");
        }
    }

    #[tokio::test]
    async fn swapped_dictation_learns_nothing() {
        let p = Arc::new(FakePlatform::new(vec![field("", 1)]));
        let d = deps_heard(p.clone(), heard("ask kartik ने"));
        let (at, offer) = offered(&d).await;
        let pasted = offer.pasted.clone();
        d.store_offer(at, offer);
        assert_eq!(d.swap(at), "copied");
        // The user then fixes a name: a swapped dictation learns not even that.
        let edited = pasted.replace("kartik", "Karthik");
        assert_ne!(edited, pasted);
        p.set_fields(vec![field(&pasted, 1), field(&pasted, 1), field(&edited, 1)]);
        let events = learn_after(&d, pasted, at, 1, Arc::new(AtomicBool::new(false)), enter_now()).await;
        assert!(events.is_empty());
        assert!(d.dict.lock().unwrap().entries.is_empty());
        assert_eq!(d.history.lock().unwrap().items[0].final_text, None);
    }

    #[tokio::test]
    async fn no_offer_without_an_ask_or_a_match() {
        // Nothing doubted; or the doubted word is not in what was pasted.
        let none = Heard { text: NE.into(), ask: None };
        for h in [none, heard("मैं कल आऊँगा।")] {
            let p = Arc::new(FakePlatform::new(vec![field("", 1)]));
            p.set_caret(Some(Caret { element_id: 1, offset: 0 }));
            let d = deps_heard(p, h);
            assert!(matches!(process(&d, speech()).await, Outcome::Inserted { offer: None, .. }));
        }
    }
}
