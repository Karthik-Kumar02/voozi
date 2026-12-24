pub mod capture;
pub mod commands;
pub mod dictation;
pub mod engine;
pub mod gesture;
pub mod glass;
pub mod hotkey;
pub mod local_engine;
pub mod machine;
pub mod migrate;
pub mod observe;
pub mod platform;

use commands::AppState;
use dictation::{Controller, Deps, Emit};
use engine::{LazyAsr, SwitchProvider};
use local_engine::{EngineStatus, LocalEngine};
use voozi_core::model_store::remove_old_models;
use voozi_core::models::ModelSpec;
use voozi_core::pipeline::{unload, warm_up};
use voozi_core::providers::OllamaProvider;
use voozi_core::settings::{LocalEngineKind, ProviderKind, Settings};
use voozi_core::store;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, RunEvent, WindowEvent};

const OVERLAY_W: f64 = 240.0;
pub(crate) const OVERLAY_H: f64 = 80.0;
const OVERLAY_BOTTOM_GAP: f64 = 64.0;

/// A monitor as (x, y, width, height, scale), all in physical pixels.
type MonitorRect = (i32, i32, u32, u32, f64);

fn monitor_at(monitors: &[MonitorRect], cursor: (f64, f64)) -> Option<&MonitorRect> {
    let inside = |&&(x, y, w, h, _): &&MonitorRect| {
        cursor.0 >= x as f64 && cursor.0 < x as f64 + w as f64 && cursor.1 >= y as f64 && cursor.1 < y as f64 + h as f64
    };
    monitors.iter().find(inside).or(monitors.first())
}

/// Bottom center of the monitor under the cursor (physical pixels), 64 px
/// above its bottom edge (so the 40 px pill sits 104 px up); the first monitor when the cursor is on none.
fn overlay_position(monitors: &[MonitorRect], cursor: (f64, f64)) -> Option<(f64, f64)> {
    let &(x, y, w, h, s) = monitor_at(monitors, cursor)?;
    Some((x as f64 + (w as f64 - OVERLAY_W * s) / 2.0, y as f64 + h as f64 - (OVERLAY_H + OVERLAY_BOTTOM_GAP) * s))
}

/// The physical top-left that keeps a pill of logical `size` centred on `anchor` (physical pixels).
pub(crate) fn pill_frame(anchor: (f64, f64), size: (f64, f64), scale: f64) -> (f64, f64) {
    (anchor.0 - size.0 * scale / 2.0, anchor.1 - size.1 * scale / 2.0)
}

/// Physical centre of the box `place_overlay` last placed; `overlay_frame` resizes around it.
pub struct OverlayAnchor(pub Mutex<(f64, f64)>);

/// Move the overlay to the screen the user is working on. Tauri's
/// monitor_from_point expects logical points on macOS while cursor_position is
/// physical, so the monitor is matched here instead.
pub(crate) fn place_overlay(app: &AppHandle) {
    let Some(w) = app.get_webview_window("overlay") else { return };
    let Ok(monitors) = app.available_monitors() else { return };
    let rects: Vec<MonitorRect> = monitors
        .iter()
        .map(|m| (m.position().x, m.position().y, m.size().width, m.size().height, m.scale_factor()))
        .collect();
    let cursor = app.cursor_position().map(|p| (p.x, p.y)).unwrap_or((f64::MIN, f64::MIN));
    if let Some((x, y)) = overlay_position(&rects, cursor) {
        let s = monitor_at(&rects, cursor).map_or(1.0, |r| r.4);
        let anchor = (x + OVERLAY_W * s / 2.0, y + OVERLAY_H * s / 2.0);
        if let Some(a) = app.try_state::<OverlayAnchor>() {
            *a.0.lock().unwrap_or_else(|e| e.into_inner()) = anchor;
        }
        if glass::current().pill {
            // The window is the pill: keep its current size (a mid-exit pill must not jump to 240 x 80).
            let size = w.inner_size().map_or((OVERLAY_W * s, OVERLAY_H * s), |z| (z.width as f64, z.height as f64));
            let (px, py) = pill_frame(anchor, size, 1.0);
            let _ = w.set_position(PhysicalPosition::new(px, py));
        } else {
            let _ = w.set_size(LogicalSize::new(OVERLAY_W, OVERLAY_H));
            let _ = w.set_position(PhysicalPosition::new(x, y));
        }
    }
}

/// A (not yet started) bundled engine for `spec`, with this machine's fallback chain.
pub(crate) fn new_engine(data_dir: &Path, engines_dir: &Path, spec: &ModelSpec) -> Arc<LocalEngine> {
    LocalEngine::new(local_engine::chain(data_dir, engines_dir, spec))
}

pub fn show_main(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Hide the settings window. On macOS the Dock icon shows only while the settings window is open.
pub fn hide_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

/// Deletes the old models only once Voozi Mini itself has answered; until then they stay on disk.
fn free_old_models(status: EngineStatus, models: &Path) -> u64 {
    if status == EngineStatus::Builtin { remove_old_models(models) } else { 0 }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    // First thing, before anything creates files in the new folder: bring Voozi's data over.
    let renamed = migrate::move_old_data(&data_dir);
    std::fs::create_dir_all(data_dir.join("models"))?;
    let first_run = !data_dir.join("settings.json").exists();
    if !first_run {
        store::backup_v1_once(&data_dir);
    }
    let settings: Settings = store::load_or_set_aside(&data_dir.join("settings.json"));
    let settings = Arc::new(Mutex::new(settings));
    let asr = Arc::new(LazyAsr::new(data_dir.join("models"), settings.clone()));

    // A helper left behind by a force-quit goes first; then the fallback chain for this machine.
    local_engine::kill_stale(&data_dir);
    let engines_dir = app.path().resource_dir()?.join("engines");
    let spec = voozi_core::models::model();
    let local = new_engine(&data_dir, &engines_dir, spec);
    let slot = Arc::new(Mutex::new(local.clone()));
    let deps = Arc::new(Deps {
        platform: platform::current(),
        asr: asr.clone(),
        provider: Arc::new(SwitchProvider { settings: settings.clone(), local: slot.clone() }),
        dict: Arc::new(Mutex::new(store::load_or_set_aside(&data_dir.join("dictionary.json")))),
        history: Arc::new(Mutex::new(store::load_or_set_aside(&data_dir.join("history.json")))),
        settings: settings.clone(),
        data_dir: Some(data_dir.clone()),
        poll: Duration::from_millis(250),
        max_observe: Duration::from_secs(60),
        recent_learned: Default::default(),
        swaps: Default::default(),
    });

    // Every event goes to the windows; a recording start also moves the overlay
    // to the screen the user is working on.
    let handle = app.handle().clone();
    let emit: Emit = Arc::new(move |name, payload| {
        if name == "overlay-state" && payload["state"] == "recording" && payload.get("level").is_none() {
            // Reduce Transparency fires no window event; pick it up here (no-op when unchanged).
            glass::refresh(&handle);
            place_overlay(&handle);
        }
        let _ = handle.emit(name, payload);
    });

    // Hotkey events pass through here so first-run setup can check the key works.
    let (raw_tx, raw_rx) = channel();
    let (ctl_tx, ctl_rx) = channel();
    let last_hotkey_ms = Arc::new(AtomicI64::new(0));
    let seen = last_hotkey_ms.clone();
    std::thread::spawn(move || commands::forward_hotkeys(raw_rx, ctl_tx, &seen));
    let key = settings.lock().unwrap().hotkey.clone();
    let hotkey = hotkey::spawn(key, raw_tx.clone())
        .map_err(|e| eprintln!("hotkey listener not started: {e:#}"))
        .ok();

    let warm = Arc::new(AtomicBool::new(false));
    let notify = emit.clone();
    Controller::spawn(deps.clone(), ctl_rx, emit, warm.clone(), tauri::async_runtime::handle().inner().clone());

    // Start the local engine (or load Ollama's model) so dictations are fast; `warm` once settled.
    let (provider, engine) = {
        let s = settings.lock().unwrap();
        (s.provider, s.local_engine)
    };
    let (w, l, models) = (warm.clone(), local.clone(), data_dir.join("models"));
    tauri::async_runtime::spawn(async move {
        match (provider, engine) {
            (ProviderKind::Local, LocalEngineKind::Bundled) => {
                l.ensure().await;
                let status = l.status();
                tauri::async_runtime::spawn_blocking(move || {
                    let freed = free_old_models(status, &models);
                    if freed > 0 {
                        let message = format!("Freed {:.1} GB of old models", freed as f64 / 1e9);
                        notify("overlay-state", serde_json::json!({ "state": "notice", "message": message }));
                    }
                });
            }
            (ProviderKind::Local, LocalEngineKind::Ollama) => {
                let _ = warm_up(&OllamaProvider::default()).await;
            }
            _ => {}
        }
        w.store(true, Ordering::SeqCst);
    });
    app.manage(asr.clone());
    std::thread::spawn(move || asr.preload());

    app.manage(AppState {
        deps,
        hotkey: Mutex::new(hotkey),
        warm,
        last_hotkey_ms,
        hotkey_tx: raw_tx,
        local: slot,
        engines_dir,
        downloading: AtomicBool::new(false),
        renamed,
    });

    app.manage(OverlayAnchor(Mutex::new((0.0, 0.0))));
    app.manage(glass::GlassState::default());

    // The windows come after the state their pages call into ("create": false in tauri.conf.json).
    for w in app.config().app.windows.clone() {
        tauri::WebviewWindowBuilder::from_config(app.handle(), &w)?.build()?;
    }

    if let Some(o) = app.get_webview_window("overlay") {
        let _ = o.set_ignore_cursor_events(true);
        commands::keep_overlay_inactive(&o);
        place_overlay(app.handle());
        let _ = o.show();
    }
    glass::refresh(app.handle());

    // Standard macOS app menu plus Settings… (Cmd+,), which opens the main window.
    #[cfg(target_os = "macos")]
    {
        let menu = Menu::default(app.handle())?;
        if let Some(MenuItemKind::Submenu(app_menu)) = menu.items()?.first() {
            let settings = MenuItem::with_id(app, "settings", "Settings…", true, Some("CmdOrCtrl+,"))?;
            app_menu.insert_items(&[&settings, &PredefinedMenuItem::separator(app)?], 2)?;
        }
        app.set_menu(menu)?;
        app.on_menu_event(|app, e| {
            if e.id() == "settings" {
                show_main(app);
            }
        });
    }

    let open = MenuItem::with_id(app, "open", "Open Voozi", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Voozi", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let tray = TrayIconBuilder::new().menu(&menu).tooltip("Voozi").on_menu_event(|app, e| match e.id.as_ref() {
        "open" => show_main(app),
        "quit" => app.exit(0),
        _ => {}
    });
    // macOS tints a template icon to match a light or dark menu bar.
    #[cfg(target_os = "macos")]
    let tray = tray.icon(tauri::include_image!("icons/tray.png")).icon_as_template(true);
    tray.build(app)?;

    // The window shows on launch only while setup is unfinished.
    if commands::setup_needed(&data_dir, &settings.lock().unwrap(), renamed).is_some() {
        show_main(app.handle());
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[allow(unused_mut)] // only the macOS policy call below needs mut
    let mut app = tauri::Builder::default()
        // Launching Voozi again brings up the running copy instead of starting a second one.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_main(app)))
        .plugin(tauri_plugin_opener::init())
        .setup(setup)
        .on_window_event(|w, e| {
            // Closing the settings window only hides it; Voozi keeps running in the tray.
            if let WindowEvent::CloseRequested { api, .. } = e && w.label() == "main" {
                api.prevent_close();
                hide_main(w.app_handle());
            }
            // Reduce Transparency or the appearance may have changed; refresh is a no-op when not.
            if matches!(e, WindowEvent::ThemeChanged(_)) || (matches!(e, WindowEvent::Focused(true)) && w.label() == "main") {
                glass::refresh(w.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::set_settings,
            commands::list_dictionary,
            commands::upsert_entry,
            commands::delete_entry,
            commands::star_entry,
            commands::import_dictionary,
            commands::export_dictionary,
            commands::list_history,
            commands::clear_history,
            commands::fix_word_cmd,
            commands::undo_learn,
            commands::swap_fix,
            commands::recent_learned,
            commands::set_api_key,
            commands::has_api_key,
            commands::reinsert,
            commands::get_glass,
            commands::overlay_interactive,
            commands::overlay_frame,
            commands::needs_setup,
            commands::globe_key_warning,
            commands::ollama_status,
            commands::pull_model,
            commands::whisper_ready,
            commands::download_whisper,
            commands::request_accessibility,
            commands::accessibility_status,
            commands::request_microphone,
            commands::list_mics,
            commands::open_settings_pane,
            commands::hotkey_health,
            commands::models_status,
            commands::download_models,
            commands::engine_status,
            commands::retry_engine,
            commands::try_builtin_switch,
            commands::dismiss_builtin_offer,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Voozi");
    // tao applies its default Regular policy at launch, overriding LSUIElement and showing a Dock
    // icon; setting the policy here, before the loop starts, keeps it out of the Dock.
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    app.run(|app, event| {
        // Clicking the Dock icon brings the settings window back.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            show_main(app);
        }
        if let RunEvent::Exit = event {
            // Stop the helper, or free Ollama's model memory; never block quitting for long.
            if let Some(state) = app.try_state::<AppState>() {
                state.local.lock().unwrap_or_else(|e| e.into_inner()).stop();
                let s = state.deps.settings.lock().unwrap_or_else(|e| e.into_inner());
                if s.local_engine == LocalEngineKind::Ollama {
                    drop(s);
                    tauri::async_runtime::block_on(async {
                        let _ = tokio::time::timeout(Duration::from_secs(1), unload(&OllamaProvider::default())).await;
                    });
                }
            }
            if let Some(asr) = app.try_state::<Arc<LazyAsr>>() {
                asr.unload();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_models_go_only_when_voozi_mini_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("mlx-gemma4-e2b");
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("a"), [0u8; 10]).unwrap();
        let reason = String::new();
        for s in [EngineStatus::Starting, EngineStatus::Backup { reason: reason.clone() }, EngineStatus::Paused { reason }] {
            assert_eq!(free_old_models(s, tmp.path()), 0);
            assert!(old.exists());
        }
        assert_eq!(free_old_models(EngineStatus::Builtin, tmp.path()), 10);
        assert!(!old.exists());
    }

    #[test]
    fn overlay_goes_bottom_center_of_monitor_under_cursor() {
        let mons = [(0, 0, 3024, 1964, 2.0), (3024, 0, 1920, 1080, 1.0)];
        // Retina screen: 240x80 logical is 480x160 physical, 64 logical above the bottom.
        assert_eq!(overlay_position(&mons, (1679.0, 1420.0)), Some((1272.0, 1964.0 - 160.0 - 128.0)));
        assert_eq!(overlay_position(&mons, (3500.0, 10.0)), Some((3024.0 + 840.0, 1080.0 - 80.0 - 64.0)));
        // Cursor outside every monitor: use the first one.
        assert_eq!(overlay_position(&mons, (-5.0, -5.0)), Some((1272.0, 1676.0)));
        assert_eq!(overlay_position(&[], (0.0, 0.0)), None);
    }

    #[test]
    fn pill_frame_keeps_the_pill_centred_on_the_anchor() {
        assert_eq!(pill_frame((1000.0, 500.0), (56.0, 20.0), 2.0), (944.0, 480.0));
        assert_eq!(pill_frame((1000.0, 500.0), (240.0, 80.0), 1.0), (880.0, 460.0));
    }

    #[test]
    fn windows_are_built_in_setup_after_the_state() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        for w in conf["app"]["windows"].as_array().unwrap() {
            assert_eq!(w["create"], false, "{}", w["label"]);
        }
    }
}
