//! OS adapters behind one trait, plus the insertion logic they share (spec s3).

use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldText {
    pub value: String,
    pub is_password: bool,
    pub element_id: u64,
}

/// A collapsed selection in a text field: where typing would go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caret {
    pub element_id: u64,
    /// UTF-16 units from the start of the field.
    pub offset: usize,
}

/// Start and length, in UTF-16 units, of `text` if it ends at `offset`.
pub fn units_before(offset: usize, text: &str) -> Option<(usize, usize)> {
    let len = text.encode_utf16().count();
    (len > 0).then_some((offset.checked_sub(len)?, len))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteOutcome {
    Pasted,
    Copied,
    /// A password field: nothing is typed.
    Blocked,
    /// Secure input is on but the field is not a password field: another app holds it.
    SecureInput,
}

#[derive(Debug, Clone)]
pub enum ClipboardSnapshot {
    Empty,
    Text(String),
    Image(arboard::ImageData<'static>),
    /// Every item and every type on the clipboard, as raw bytes (files, rich
    /// text, password-manager markers). Used where the OS allows it.
    Items(Vec<Vec<(String, Vec<u8>)>>),
}

pub trait Platform: Send + Sync {
    /// The focused text element, or `None` when nothing text-like has focus.
    /// `value` is empty when the app does not expose its text.
    fn focused_field(&self) -> Option<FieldText>;
    fn secure_input(&self) -> bool;
    fn frontmost_app(&self) -> Option<String>;
    fn snapshot_clipboard(&self) -> ClipboardSnapshot;
    fn restore_clipboard(&self, s: ClipboardSnapshot);
    /// Put `text` on the clipboard and send the OS paste shortcut.
    fn paste(&self, text: &str) -> PasteOutcome;
    fn accessibility_trusted(&self, prompt: bool) -> bool;
    /// The caret in the focused field. None when it cannot be read or text is selected.
    fn caret(&self) -> Option<Caret> {
        None
    }
    /// Select `expected` just before `caret`. True only when the caret is still
    /// there and the selection reads back as `expected`; otherwise the caret is
    /// left or put back where it was.
    fn select_before_caret(&self, _caret: Caret, _expected: &str) -> bool {
        false
    }
    /// Drop a selection again when the paste over it never went out.
    fn place_caret(&self, _caret: Caret) {}
    /// Wall clock and sleep, here so tests can run on a virtual clock.
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn sleep(&self, d: Duration) {
        std::thread::sleep(d)
    }
}

pub mod fake;
#[cfg(target_os = "macos")]
pub mod macos;

/// The adapter for the OS this build targets.
pub fn current() -> std::sync::Arc<dyn Platform> {
    #[cfg(target_os = "macos")]
    return std::sync::Arc::new(macos::MacPlatform::new());
    #[cfg(not(target_os = "macos"))]
    return std::sync::Arc::new(fake::FakePlatform::new(vec![None]));
}

/// First look at the field after sending the paste shortcut.
const PASTE_SETTLE: Duration = Duration::from_millis(150);
const PASTE_POLL: Duration = Duration::from_millis(50);
/// A field that never shows any text gets this long to read the clipboard.
const PASTE_UNREADABLE: Duration = Duration::from_millis(500);
const PASTE_MAX: Duration = Duration::from_secs(1);

/// Wait until `landed` sees the paste in the focused field, so the clipboard is not restored
/// before a slow app has read it (it could paste the old clipboard). False when it never did.
/// A field that shows no text at all is given up on after `unreadable`.
fn wait_for_paste(platform: &dyn Platform, unreadable: Duration, landed: impl Fn(&FieldText) -> bool) -> bool {
    let start = platform.now();
    platform.sleep(PASTE_SETTLE);
    let mut readable = false;
    loop {
        if let Some(f) = platform.focused_field() {
            if landed(&f) {
                return true;
            }
            readable |= !f.value.is_empty();
        }
        let waited = platform.now() - start;
        if waited >= PASTE_MAX || (!readable && waited >= unreadable) {
            return false;
        }
        platform.sleep(PASTE_POLL);
    }
}

/// The field changed and holds `text`. `was`, the field before the paste, may have held `text`
/// already (the same sentence earlier, or a swap that only drops a letter).
fn shows(f: &FieldText, text: &str, was: &str) -> bool {
    f.value != was && f.value.contains(text)
}

/// Insert `text` into the focused field (spec s3). Password fields and secure
/// input get nothing typed; the text goes to the clipboard so it is not lost.
pub fn insert(platform: &dyn Platform, text: &str) -> PasteOutcome {
    insert_into(platform, text).0
}

/// `insert`, also returning the field it targeted (for observation afterward).
pub fn insert_into(platform: &dyn Platform, text: &str) -> (PasteOutcome, Option<FieldText>) {
    let t = Instant::now();
    let field = platform.focused_field();
    let field_ms = t.elapsed().as_millis();
    let copy = |outcome| {
        platform.restore_clipboard(ClipboardSnapshot::Text(text.to_string()));
        (outcome, None)
    };
    let Some(field) = field else { return copy(PasteOutcome::Copied) };
    if field.is_password {
        return copy(PasteOutcome::Blocked);
    }
    if platform.secure_input() {
        return copy(PasteOutcome::SecureInput);
    }
    // ponytail: caret position unknown, so the end of the value stands in for "before the caret".
    let needs_space = field.value.chars().last().is_some_and(|c| !c.is_whitespace());
    let text = if needs_space { format!(" {text}") } else { text.to_string() };
    eprintln!("timing: field read {field_ms} ms");
    (paste_restoring(platform, &text, &field.value), Some(field))
}

/// Paste `text`, then put the user's clipboard back once the field has it, or after a while.
fn paste_restoring(platform: &dyn Platform, text: &str, was: &str) -> PasteOutcome {
    let t = Instant::now();
    let before = platform.snapshot_clipboard();
    let outcome = platform.paste(text);
    let sent = t.elapsed().as_millis();
    if outcome == PasteOutcome::Pasted {
        wait_for_paste(platform, PASTE_UNREADABLE, |f| shows(f, text.trim(), was));
        platform.restore_clipboard(before);
    }
    eprintln!("timing: paste sent {sent} ms, landed+restored {} ms", t.elapsed().as_millis());
    outcome
}

/// Paste `corrected` over `pasted`, selected just before `caret`. True once the field or the caret
/// shows it, and only then is the user's clipboard put back: an unconfirmed paste may still be on
/// its way, so `corrected` stays on the clipboard and nothing is left selected.
pub fn paste_over(platform: &dyn Platform, caret: Caret, pasted: &str, corrected: &str, was: &str) -> bool {
    let units = |s: &str| s.encode_utf16().count();
    // Where the caret lands. The offset it already had proves nothing.
    let end = (caret.offset + units(corrected)).checked_sub(units(pasted)).filter(|&end| end != caret.offset);
    let before = platform.snapshot_clipboard();
    let landed = platform.paste(corrected) == PasteOutcome::Pasted
        && wait_for_paste(platform, PASTE_MAX, |f| {
            f.element_id == caret.element_id
                && (shows(f, corrected, was) || end.is_some_and(|offset| platform.caret() == Some(Caret { offset, ..caret })))
        });
    if landed {
        platform.restore_clipboard(before);
    } else {
        platform.place_caret(caret);
    }
    landed
}

#[cfg(test)]
mod tests {
    use super::fake::FakePlatform;
    use super::*;

    fn field(value: &str, is_password: bool) -> Option<FieldText> {
        Some(FieldText { value: value.into(), is_password, element_id: 7 })
    }

    fn clip_text(p: &FakePlatform) -> Option<String> {
        match p.snapshot_clipboard() {
            ClipboardSnapshot::Text(t) => Some(t),
            _ => None,
        }
    }

    #[test]
    fn insert_blocked_in_password_field() {
        let p = FakePlatform::new(vec![field("", true)]);
        assert_eq!(insert(&p, "secret words"), PasteOutcome::Blocked);
        assert_eq!(clip_text(&p).as_deref(), Some("secret words"));
        assert!(p.pastes().is_empty());

        // A password field stays Blocked even with secure input on.
        let p = FakePlatform::new(vec![field("", true)]);
        p.set_secure_input(true);
        assert_eq!(insert(&p, "x"), PasteOutcome::Blocked);
    }

    #[test]
    fn insert_names_secure_input_held_by_another_app() {
        let p = FakePlatform::new(vec![field("", false)]);
        p.set_secure_input(true);
        assert_eq!(insert(&p, "x"), PasteOutcome::SecureInput);
        assert_eq!(clip_text(&p).as_deref(), Some("x"));
        assert!(p.pastes().is_empty());
    }

    #[test]
    fn insert_copies_when_no_field() {
        let p = FakePlatform::new(vec![None]);
        assert_eq!(insert(&p, "hello"), PasteOutcome::Copied);
        assert_eq!(clip_text(&p).as_deref(), Some("hello"));
        assert!(p.pastes().is_empty());
    }

    #[test]
    fn insert_restores_clipboard() {
        let p = FakePlatform::new(vec![field("", false)]);
        p.restore_clipboard(ClipboardSnapshot::Text("old".into()));
        assert_eq!(insert(&p, "Hello world."), PasteOutcome::Pasted);
        assert_eq!(p.pastes(), vec!["Hello world."]);
        assert_eq!(clip_text(&p).as_deref(), Some("old"));
    }

    #[test]
    fn insert_adds_leading_space() {
        let p = FakePlatform::new(vec![field("Dear team,", false)]);
        insert(&p, "Hello.");
        let p2 = FakePlatform::new(vec![field("Dear team, ", false)]);
        insert(&p2, "Hello.");
        let p3 = FakePlatform::new(vec![field("", false)]);
        insert(&p3, "Hello.");
        assert_eq!(p.pastes(), vec![" Hello."]);
        assert_eq!(p2.pastes(), vec!["Hello."]);
        assert_eq!(p3.pastes(), vec!["Hello."]);
    }

    #[test]
    fn insert_waits_for_paste_to_land_before_restoring() {
        // The field shows the text on the third look: settle 150 ms, then two 50 ms polls.
        let p = FakePlatform::new(vec![field("", false), field("", false), field("", false), field("Hello.", false)]);
        p.restore_clipboard(ClipboardSnapshot::Text("old".into()));
        insert(&p, "Hello.");
        assert_eq!(p.slept(), Duration::from_millis(250));
        assert_eq!(clip_text(&p).as_deref(), Some("old"));
        // Restored only after the read that showed the pasted text.
        assert_eq!(p.focused_field().map(|f| f.value).as_deref(), Some("Hello."));
    }

    #[test]
    fn insert_into_unreadable_field_waits_half_a_second() {
        let p = FakePlatform::new(vec![field("", false)]);
        p.restore_clipboard(ClipboardSnapshot::Empty);
        insert(&p, "Hello.");
        assert_eq!(p.slept(), Duration::from_millis(500));
        assert!(matches!(p.snapshot_clipboard(), ClipboardSnapshot::Empty), "empty clipboard restored as empty");
    }

    #[test]
    fn paste_restoring_restores_the_clipboard() {
        let p = FakePlatform::new(vec![field("abc nahin", false)]);
        p.restore_clipboard(ClipboardSnapshot::Text("mine".into()));
        assert_eq!(paste_restoring(&p, "nahin", ""), PasteOutcome::Pasted);
        assert_eq!(p.pastes(), vec!["nahin"]);
        assert_eq!(clip_text(&p).as_deref(), Some("mine"));
    }

    /// Text the field already held must not count as the paste having landed.
    #[test]
    fn paste_restoring_waits_for_the_field_to_change() {
        let p = FakePlatform::new(vec![field("hain", false), field("hain", false), field("hai", false)]);
        paste_restoring(&p, "hai", "hain");
        assert_eq!(p.slept(), Duration::from_millis(250));
    }

    /// The field already ends with the same sentence: nothing has landed until it changes.
    #[test]
    fn insert_does_not_take_old_text_for_the_paste() {
        let old = field("Yes.", false);
        let p = FakePlatform::new(vec![old.clone(), old.clone(), old, field("Yes. Yes.", false)]);
        insert(&p, "Yes.");
        assert_eq!(p.slept(), Duration::from_millis(250));
    }

    /// Same length: the caret sits where it sat, which proves nothing.
    #[test]
    fn paste_over_does_not_trust_a_caret_that_would_not_move() {
        let p = FakePlatform::new(vec![field("kal", false)]);
        let caret = Caret { element_id: 7, offset: 3 };
        p.set_caret(Some(caret));
        assert!(!paste_over(&p, caret, "kal", "aaj", "kal"));
        assert_eq!(p.placed(), [caret]);
        assert_eq!(clip_text(&p).as_deref(), Some("aaj"));
    }

    #[test]
    fn units_before_counts_utf16() {
        // Four Devanagari units, a space, and two for the emoji.
        assert_eq!("\u{0928}\u{0939}\u{0940}\u{0902} \u{1F600}".encode_utf16().count(), 7);
        assert_eq!(units_before(10, "\u{0928}\u{0939}\u{0940}\u{0902} \u{1F600}"), Some((3, 7)));
        assert_eq!(units_before(7, "\u{0928}\u{0939}\u{0940}\u{0902} \u{1F600}"), Some((0, 7)));
        assert_eq!(units_before(6, "\u{0928}\u{0939}\u{0940}\u{0902} \u{1F600}"), None);
        assert_eq!(units_before(6, ""), None);
    }

    /// Only the fake: the real `select_before_caret` needs Accessibility permission and a focused
    /// text field in another app, so the hand check alone covers it.
    #[test]
    fn the_fake_platform_selects_only_matching_text_at_its_caret() {
        let p = FakePlatform::new(vec![None]);
        let text = "\u{1F600} \u{092E}\u{0948}\u{0902} \u{0928}\u{0947}";
        let caret = Caret { element_id: 7, offset: text.encode_utf16().count() };
        p.set_document(text);
        p.set_caret(Some(caret));
        assert!(!p.select_before_caret(Caret { offset: caret.offset - 1, ..caret }, "\u{0928}\u{0947}"));
        assert!(!p.select_before_caret(Caret { element_id: 8, ..caret }, "\u{0928}\u{0947}"));
        assert!(!p.select_before_caret(caret, "\u{092E}\u{0948}\u{0902}"));
        assert!(p.select_before_caret(caret, "\u{092E}\u{0948}\u{0902} \u{0928}\u{0947}"));
        assert_eq!(p.selections(), vec!["\u{092E}\u{0948}\u{0902} \u{0928}\u{0947}"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn clipboard_snapshot_roundtrip() {
        use std::borrow::Cow;
        let p = super::macos::MacPlatform::new();
        let img = arboard::ImageData { width: 3, height: 2, bytes: Cow::Owned(vec![200u8; 3 * 2 * 4]) };
        arboard::Clipboard::new().unwrap().set_image(img).unwrap();
        let snap = p.snapshot_clipboard();
        p.restore_clipboard(ClipboardSnapshot::Text("temporary".into()));
        p.restore_clipboard(snap);
        let back = arboard::Clipboard::new().unwrap().get_image().unwrap();
        assert_eq!((back.width, back.height), (3, 2));
    }

    /// Rich text and a password manager's "concealed" marker survive a paste.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn clipboard_keeps_every_type() {
        use objc2::runtime::ProtocolObject;
        use objc2_app_kit::{NSPasteboard, NSPasteboardItem};
        use objc2_foundation::{NSArray, NSData, NSString};
        let p = super::macos::MacPlatform::new();
        let users = p.snapshot_clipboard();
        let pb = NSPasteboard::generalPasteboard();
        let rtf = b"{\\rtf1 hi}".to_vec();
        let item = NSPasteboardItem::new();
        item.setData_forType(&NSData::with_bytes(&rtf), &NSString::from_str("public.rtf"));
        item.setData_forType(&NSData::with_bytes(b"hi"), &NSString::from_str("public.utf8-plain-text"));
        item.setData_forType(&NSData::with_bytes(b""), &NSString::from_str("org.nspasteboard.ConcealedType"));
        pb.clearContents();
        pb.writeObjects(&NSArray::from_retained_slice(&[ProtocolObject::from_retained(item)]));

        let snap = p.snapshot_clipboard();
        p.restore_clipboard(ClipboardSnapshot::Text("temporary".into()));
        p.restore_clipboard(snap);
        let back = pb.dataForType(&NSString::from_str("public.rtf")).map(|d| d.to_vec());
        let concealed = pb.dataForType(&NSString::from_str("org.nspasteboard.ConcealedType")).is_some();
        p.restore_clipboard(users);
        assert_eq!(back, Some(rtf));
        assert!(concealed, "concealed marker restored");
    }
}
