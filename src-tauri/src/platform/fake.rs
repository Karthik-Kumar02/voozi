//! Scripted platform for tests: focused-field values are served in order (the
//! last one repeats), pastes are recorded, and the clipboard is in memory.
use super::{Caret, ClipboardSnapshot, FieldText, PasteOutcome, Platform, units_before};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct FakePlatform {
    fields: Mutex<VecDeque<Option<FieldText>>>,
    pastes: Mutex<Vec<String>>,
    clipboard: Mutex<ClipboardSnapshot>,
    secure: AtomicBool,
    app_fails: AtomicBool,
    paste_fails: AtomicBool,
    caret: Mutex<Option<Caret>>,
    caret_after_paste: Mutex<Option<Caret>>,
    /// The focused field's text, for selections.
    document: Mutex<String>,
    selections: Mutex<Vec<String>>,
    placed: Mutex<Vec<Caret>>,
    start: Instant,
    slept: Mutex<Duration>,
}

impl FakePlatform {
    pub fn new(fields: Vec<Option<FieldText>>) -> Self {
        FakePlatform {
            fields: Mutex::new(fields.into()),
            pastes: Mutex::new(vec![]),
            clipboard: Mutex::new(ClipboardSnapshot::Empty),
            secure: AtomicBool::new(false),
            app_fails: AtomicBool::new(false),
            paste_fails: AtomicBool::new(false),
            caret: Mutex::new(None),
            caret_after_paste: Mutex::new(None),
            document: Mutex::new(String::new()),
            selections: Mutex::new(vec![]),
            placed: Mutex::new(vec![]),
            start: Instant::now(),
            slept: Mutex::new(Duration::ZERO),
        }
    }

    /// Replace the scripted focused-field values (what the user does next).
    pub fn set_fields(&self, fields: Vec<Option<FieldText>>) {
        *self.fields.lock().unwrap() = fields.into();
    }

    pub fn set_secure_input(&self, on: bool) {
        self.secure.store(on, Ordering::SeqCst);
    }

    pub fn fail_frontmost_app(&self) {
        self.app_fails.store(true, Ordering::SeqCst);
    }

    pub fn set_caret(&self, caret: Option<Caret>) {
        *self.caret.lock().unwrap() = caret;
    }

    /// Where the next paste leaves the caret.
    pub fn set_caret_after_paste(&self, caret: Caret) {
        *self.caret_after_paste.lock().unwrap() = Some(caret);
    }

    pub fn set_document(&self, text: &str) {
        *self.document.lock().unwrap() = text.into();
    }

    /// The paste shortcut cannot be sent.
    pub fn fail_paste(&self) {
        self.paste_fails.store(true, Ordering::SeqCst);
    }

    /// Text of each selection that succeeded.
    pub fn selections(&self) -> Vec<String> {
        self.selections.lock().unwrap().clone()
    }

    /// Carets put back after a selection.
    pub fn placed(&self) -> Vec<Caret> {
        self.placed.lock().unwrap().clone()
    }

    /// Virtual time slept so far.
    pub fn slept(&self) -> Duration {
        *self.slept.lock().unwrap()
    }

    pub fn pastes(&self) -> Vec<String> {
        self.pastes.lock().unwrap().clone()
    }
}

impl Platform for FakePlatform {
    fn focused_field(&self) -> Option<FieldText> {
        let mut q = self.fields.lock().unwrap();
        if q.len() > 1 { q.pop_front().flatten() } else { q.front().cloned().flatten() }
    }
    fn secure_input(&self) -> bool {
        self.secure.load(Ordering::SeqCst)
    }
    fn frontmost_app(&self) -> Option<String> {
        assert!(!self.app_fails.load(Ordering::SeqCst), "scripted frontmost_app failure");
        Some("FakeApp".into())
    }
    fn snapshot_clipboard(&self) -> ClipboardSnapshot {
        self.clipboard.lock().unwrap().clone()
    }
    fn restore_clipboard(&self, s: ClipboardSnapshot) {
        *self.clipboard.lock().unwrap() = s;
    }
    fn paste(&self, text: &str) -> PasteOutcome {
        *self.clipboard.lock().unwrap() = ClipboardSnapshot::Text(text.into());
        if self.paste_fails.load(Ordering::SeqCst) {
            return PasteOutcome::Copied;
        }
        self.pastes.lock().unwrap().push(text.into());
        if let Some(caret) = self.caret_after_paste.lock().unwrap().take() {
            self.set_caret(Some(caret));
        }
        PasteOutcome::Pasted
    }
    fn accessibility_trusted(&self, _prompt: bool) -> bool {
        true
    }
    fn caret(&self) -> Option<Caret> {
        *self.caret.lock().unwrap()
    }
    fn select_before_caret(&self, caret: Caret, expected: &str) -> bool {
        let units: Vec<u16> = self.document.lock().unwrap().encode_utf16().collect();
        let read = units_before(caret.offset, expected).and_then(|(start, len)| units.get(start..start + len));
        let ok = self.caret() == Some(caret) && read.is_some_and(|r| String::from_utf16_lossy(r) == expected);
        if ok {
            self.selections.lock().unwrap().push(expected.into());
        }
        ok
    }
    fn place_caret(&self, caret: Caret) {
        self.placed.lock().unwrap().push(caret);
    }
    fn now(&self) -> Instant {
        self.start + self.slept()
    }
    fn sleep(&self, d: Duration) {
        *self.slept.lock().unwrap() += d;
    }
}
