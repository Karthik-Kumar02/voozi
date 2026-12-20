//! Who gets native glass: the sidebar always (macOS makes it opaque itself under Reduce
//! Transparency), the pill only when the OS is not asked to reduce transparency and native pill
//! glass is switched on. Applied live: `refresh` runs after the windows exist, on a theme change
//! and when the settings window gains focus.
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

/// Result of the native pill glass spike. Not run in this build, so the pill is solid.
/// Debug aid: launch with `VOOZI_PILL_GLASS=1` to try native glass without a rebuild.
const PILL_GLASS_MAC: bool = false;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Glass {
    pub pill: bool,
    pub sidebar: bool,
}

pub fn glass_for(transparency: bool, pill_native: bool) -> Glass {
    Glass { pill: transparency && pill_native, sidebar: true }
}

/// The glass last applied (None before the first `refresh`).
#[derive(Default)]
pub struct GlassState(Mutex<Option<Glass>>);

/// System Settings > Accessibility > Display > Reduce transparency is off.
fn transparency() -> bool {
    use objc2_app_kit::NSWorkspace;
    !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
}

pub fn current() -> Glass {
    let native = PILL_GLASS_MAC || std::env::var("VOOZI_PILL_GLASS").is_ok_and(|v| v == "1");
    glass_for(transparency(), native)
}

/// Recompute the glass; when it changed (or on the first call) apply it to the overlay and tell
/// both pages with `glass-changed`. Never shows or focuses a window.
/// True while the overlay is on the native glass path.
pub fn pill_on(app: &AppHandle) -> bool {
    app.try_state::<GlassState>().is_some_and(|g| g.0.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|n| n.pill))
}

pub fn refresh(app: &AppHandle) {
    let now = current();
    let Some(state) = app.try_state::<GlassState>() else { return };
    {
        let mut last = state.0.lock().unwrap_or_else(|e| e.into_inner());
        if *last == Some(now) {
            return;
        }
        *last = Some(now);
    }
    if let Some(o) = app.get_webview_window("overlay") {
        if now.pill {
            use tauri::window::{Effect, EffectsBuilder};
            let radius = (crate::OVERLAY_H / 2.0).round();
            crate::commands::OVERLAY_RADIUS.store(radius as i64, std::sync::atomic::Ordering::Relaxed);
            crate::commands::set_overlay_alpha(&o, 0.0);
            let _ = o.set_effects(EffectsBuilder::new().effect(Effect::HudWindow).radius(radius).build());
        } else {
            crate::commands::OVERLAY_RADIUS.store(-1, std::sync::atomic::Ordering::Relaxed);
            let _ = o.set_effects(None);
            crate::commands::set_overlay_alpha(&o, 1.0);
            crate::place_overlay(app);
        }
    }
    let _ = app.emit("glass-changed", now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_for_pill_follows_transparency_and_the_flag() {
        assert!(glass_for(true, true).pill);
        assert!(!glass_for(true, false).pill);
        assert!(!glass_for(false, true).pill);
    }

    #[test]
    fn glass_for_sidebar_is_always_on() {
        for (t, n) in [(true, true), (true, false), (false, true), (false, false)] {
            assert!(glass_for(t, n).sidebar);
        }
    }
}
