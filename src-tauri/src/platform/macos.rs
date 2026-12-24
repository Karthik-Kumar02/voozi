//! macOS adapter: Accessibility for the focused field, Carbon for secure input,
//! arboard for the clipboard, enigo for Cmd+V.
use super::{Caret, ClipboardSnapshot, FieldText, PasteOutcome, Platform, units_before};
use accessibility_sys::{
    AXError, AXIsProcessTrustedWithOptions, AXUIElementCopyAttributeValue, AXUIElementCreateApplication,
    AXUIElementCreateSystemWide, AXUIElementRef, AXUIElementSetAttributeValue, AXUIElementSetMessagingTimeout,
    kAXErrorAPIDisabled, kAXErrorNoValue, kAXErrorSuccess, kAXFocusedUIElementAttribute, kAXRoleAttribute,
    kAXSecureTextFieldSubrole, kAXSubroleAttribute, kAXTrustedCheckOptionPrompt, kAXValueAttribute,
    AXUIElementIsAttributeSettable, AXValueCreate, AXValueGetType, AXValueGetTypeID, AXValueGetValue, AXValueRef,
    kAXSelectedTextAttribute, kAXSelectedTextRangeAttribute, kAXValueTypeCFRange,
};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Mutex;
use voozi_core::settings::plain_app_name;
use core_foundation::base::{CFGetTypeID, CFHash, CFRange, CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem};
use objc2_foundation::{NSArray, NSData, NSString};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> bool;
}

/// Roles that can have focus but never take typed text.
const NON_TEXT_ROLES: &[&str] =
    &["AXButton", "AXCheckBox", "AXRadioButton", "AXMenuItem", "AXMenuBarItem", "AXImage", "AXPopUpButton", "AXSlider"];

/// Seconds one accessibility reply may take: a hung app must not hang dictation.
const AX_TIMEOUT: f32 = 0.25;

/// kVK_ANSI_V: the V key position, independent of keyboard layout.
const KEY_V: u32 = 9;

pub struct MacPlatform {
    /// Apps already asked to build their accessibility tree.
    enabled: Mutex<HashSet<i32>>,
}

impl MacPlatform {
    pub fn new() -> Self {
        MacPlatform { enabled: Mutex::new(HashSet::new()) }
    }
}

impl Default for MacPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl MacPlatform {

    /// The frontmost app's AX element. Electron apps (Slack, VS Code, Claude...)
    /// only expose their text once asked via AXManualAccessibility.
    fn front_app_element(&self) -> Option<CFType> {
        let pid = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier();
        let app = unsafe { CFType::wrap_under_create_rule(AXUIElementCreateApplication(pid) as CFTypeRef) };
        let el = app.as_CFTypeRef() as AXUIElementRef;
        unsafe { AXUIElementSetMessagingTimeout(el, AX_TIMEOUT) };
        if self.enabled.lock().unwrap().insert(pid) {
            let key = CFString::new("AXManualAccessibility");
            unsafe { AXUIElementSetAttributeValue(el, key.as_concrete_TypeRef(), CFBoolean::true_value().as_CFTypeRef()) };
        }
        Some(app)
    }

    /// The element with keyboard focus, in the frontmost app.
    fn focused(&self) -> Result<CFType, AXError> {
        let root = self.front_app_element().unwrap_or_else(|| {
            let sys = unsafe { CFType::wrap_under_create_rule(AXUIElementCreateSystemWide() as CFTypeRef) };
            // A hung app must not hang dictation.
            unsafe { AXUIElementSetMessagingTimeout(sys.as_CFTypeRef() as AXUIElementRef, AX_TIMEOUT) };
            sys
        });
        attr_or_err(root.as_CFTypeRef() as AXUIElementRef, kAXFocusedUIElementAttribute)
    }

    /// The focused element and its id, with the time limit on its own calls too.
    fn caret_element(&self) -> Option<(CFType, u64)> {
        let focused = self.focused().ok()?;
        unsafe { AXUIElementSetMessagingTimeout(focused.as_CFTypeRef() as AXUIElementRef, AX_TIMEOUT) };
        let id = unsafe { CFHash(focused.as_CFTypeRef()) } as u64;
        Some((focused, id))
    }
}

/// The selection as (location, length) in UTF-16 units.
fn selected_range(el: AXUIElementRef) -> Option<(usize, usize)> {
    let value = attr(el, kAXSelectedTextRangeAttribute)?;
    // Only an AXValue that holds a range may be read as one.
    if unsafe { CFGetTypeID(value.as_CFTypeRef()) != AXValueGetTypeID() } {
        return None;
    }
    let value_ref = value.as_CFTypeRef() as AXValueRef;
    if unsafe { AXValueGetType(value_ref) } != kAXValueTypeCFRange {
        return None;
    }
    let mut r = CFRange { location: 0, length: 0 };
    if !unsafe { AXValueGetValue(value_ref, kAXValueTypeCFRange, (&raw mut r).cast::<c_void>()) } {
        return None;
    }
    Some((usize::try_from(r.location).ok()?, usize::try_from(r.length).ok()?))
}

fn set_range(el: AXUIElementRef, location: usize, length: usize) -> bool {
    let r = CFRange { location: location as isize, length: length as isize };
    let value = unsafe { AXValueCreate(kAXValueTypeCFRange, (&raw const r).cast::<c_void>()) };
    if value.is_null() {
        return false;
    }
    // Create rule: released when `value` drops.
    let value = unsafe { CFType::wrap_under_create_rule(value as CFTypeRef) };
    let key = CFString::new(kAXSelectedTextRangeAttribute);
    let err = unsafe { AXUIElementSetAttributeValue(el, key.as_concrete_TypeRef(), value.as_CFTypeRef()) };
    err == kAXErrorSuccess
}

/// A paste replaces a selection only in editable text. A terminal's scrollback
/// can be selected too, and there the paste would be typed after the original.
fn editable(el: AXUIElementRef) -> bool {
    let key = CFString::new(kAXSelectedTextAttribute);
    let mut settable = 0;
    let err = unsafe { AXUIElementIsAttributeSettable(el, key.as_concrete_TypeRef(), &mut settable) };
    err == kAXErrorSuccess && settable != 0
}

/// Owned AX attribute value, or the AX error when the element does not give it.
fn attr_or_err(el: AXUIElementRef, name: &str) -> Result<CFType, AXError> {
    let key = CFString::new(name);
    let mut out: CFTypeRef = std::ptr::null();
    let err = unsafe { AXUIElementCopyAttributeValue(el, key.as_concrete_TypeRef(), &mut out) };
    if err == kAXErrorSuccess && !out.is_null() { Ok(unsafe { CFType::wrap_under_create_rule(out) }) } else { Err(err) }
}

fn attr(el: AXUIElementRef, name: &str) -> Option<CFType> {
    attr_or_err(el, name).ok()
}

/// The focused element could not be read. "Nothing focused" copies; so does
/// Accessibility being off, because the paste keystroke would be dropped too.
/// Anything else (an app still building its tree) pastes into an unknown field,
/// which observation then skips.
fn field_when_unreadable(err: AXError) -> Option<FieldText> {
    (err != kAXErrorNoValue && err != kAXErrorAPIDisabled)
        .then(|| FieldText { value: String::new(), is_password: false, element_id: 0 })
}

fn attr_string(el: AXUIElementRef, name: &str) -> Option<String> {
    attr(el, name)?.downcast::<CFString>().map(|s| s.to_string())
}

fn clipboard() -> Option<arboard::Clipboard> {
    arboard::Clipboard::new().ok()
}

impl Platform for MacPlatform {
    fn focused_field(&self) -> Option<FieldText> {
        let focused = match self.focused() {
            Ok(f) => f,
            Err(e) => return field_when_unreadable(e),
        };
        let el = focused.as_CFTypeRef() as AXUIElementRef;
        let role = attr_string(el, kAXRoleAttribute).unwrap_or_default();
        if NON_TEXT_ROLES.contains(&role.as_str()) {
            return None;
        }
        Some(FieldText {
            value: attr_string(el, kAXValueAttribute).unwrap_or_default(),
            is_password: attr_string(el, kAXSubroleAttribute).as_deref() == Some(kAXSecureTextFieldSubrole),
            element_id: unsafe { CFHash(focused.as_CFTypeRef()) } as u64,
        })
    }

    fn caret(&self) -> Option<Caret> {
        let (focused, element_id) = self.caret_element()?;
        let (offset, length) = selected_range(focused.as_CFTypeRef() as AXUIElementRef)?;
        (length == 0).then_some(Caret { element_id, offset })
    }

    fn select_before_caret(&self, caret: Caret, expected: &str) -> bool {
        let Some((focused, element_id)) = self.caret_element() else { return false };
        let el = focused.as_CFTypeRef() as AXUIElementRef;
        if element_id != caret.element_id || selected_range(el) != Some((caret.offset, 0)) || !editable(el) {
            return false;
        }
        let Some((start, len)) = units_before(caret.offset, expected) else { return false };
        if set_range(el, start, len) && attr_string(el, kAXSelectedTextAttribute).as_deref() == Some(expected) {
            return true;
        }
        // Also after a failed set: a slow app may still apply it.
        set_range(el, caret.offset, 0);
        false
    }

    fn place_caret(&self, caret: Caret) {
        if let Some((focused, element_id)) = self.caret_element()
            && element_id == caret.element_id
        {
            set_range(focused.as_CFTypeRef() as AXUIElementRef, caret.offset, 0);
        }
    }

    fn secure_input(&self) -> bool {
        unsafe { IsSecureEventInputEnabled() }
    }

    fn frontmost_app(&self) -> Option<String> {
        let ws = objc2_app_kit::NSWorkspace::sharedWorkspace();
        ws.frontmostApplication()?.localizedName().map(|n| plain_app_name(&n.to_string()))
    }

    fn snapshot_clipboard(&self) -> ClipboardSnapshot {
        let pb = NSPasteboard::generalPasteboard();
        let items: Vec<Vec<(String, Vec<u8>)>> = pb
            .pasteboardItems()
            .map(|items| {
                items
                    .iter()
                    .map(|item| {
                        item.types()
                            .iter()
                            .filter_map(|t| item.dataForType(&t).map(|d| (t.to_string(), d.to_vec())))
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default();
        if items.iter().all(|i: &Vec<_>| i.is_empty()) { ClipboardSnapshot::Empty } else { ClipboardSnapshot::Items(items) }
    }

    fn restore_clipboard(&self, s: ClipboardSnapshot) {
        let pb = NSPasteboard::generalPasteboard();
        let items = match s {
            ClipboardSnapshot::Items(items) => items,
            ClipboardSnapshot::Empty => vec![],
            ClipboardSnapshot::Text(t) => vec![vec![("public.utf8-plain-text".to_string(), t.into_bytes())]],
            ClipboardSnapshot::Image(img) => {
                if let Some(mut c) = clipboard() {
                    let _ = c.set_image(img);
                }
                return;
            }
        };
        pb.clearContents();
        let objects: Vec<_> = items
            .iter()
            .map(|types| {
                let item = NSPasteboardItem::new();
                for (t, bytes) in types {
                    item.setData_forType(&NSData::with_bytes(bytes), &NSString::from_str(t));
                }
                ProtocolObject::from_retained(item)
            })
            .collect();
        if !objects.is_empty() {
            pb.writeObjects(&NSArray::from_retained_slice(&objects));
        }
    }

    fn paste(&self, text: &str) -> PasteOutcome {
        let Some(mut c) = clipboard() else { return PasteOutcome::Copied };
        if c.set_text(text).is_err() {
            return PasteOutcome::Copied;
        }
        let sent = (|| -> Result<(), Box<dyn std::error::Error>> {
            let mut e = Enigo::new(&Settings::default())?;
            e.key(Key::Meta, Direction::Press)?;
            let r = e.raw(KEY_V as u16, Direction::Click);
            e.key(Key::Meta, Direction::Release)?;
            Ok(r?)
        })();
        if sent.is_ok() { PasteOutcome::Pasted } else { PasteOutcome::Copied }
    }

    fn accessibility_trusted(&self, prompt: bool) -> bool {
        let key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
        let opts = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::from(prompt))]);
        unsafe { AXIsProcessTrustedWithOptions(opts.as_concrete_TypeRef()) }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use accessibility_sys::{kAXErrorAPIDisabled, kAXErrorCannotComplete, kAXErrorNoValue};

    #[test]
    fn unknown_focus_still_pastes_but_no_focus_copies() {
        // Electron apps answer "cannot complete" until their tree is built: paste anyway.
        let f = field_when_unreadable(kAXErrorCannotComplete).expect("paste into the unknown field");
        assert_eq!((f.value.as_str(), f.is_password, f.element_id), ("", false, 0));
        // Nothing focused, or Accessibility off (the paste keystroke would be dropped): copy.
        assert!(field_when_unreadable(kAXErrorNoValue).is_none());
        assert!(field_when_unreadable(kAXErrorAPIDisabled).is_none());
    }
}
