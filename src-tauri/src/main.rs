#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_db;
mod config;
mod engine;
mod platform;
mod templates;
mod tray;

use app_db::SupportedAppRecord;
use config::{AppOffset, AppSnapshot, DirectFallbackConfig, RuntimeStore};
use engine::EnhanceResult;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Listener, Manager, State};

struct ManagedStore(Arc<RuntimeStore>);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigPatchPayload {
    channel_mode: Option<String>,
    template_id: Option<String>,
    auto_style_by_app: Option<bool>,
    im_auto_scene: Option<bool>,
    im_tone_id: Option<String>,
    custom_instruction: Option<String>,
    auto_snap_uia: Option<bool>,
    icon_only_visible: Option<bool>,
    show_only_when_has_draft: Option<bool>,
    icon_color_theme: Option<String>,
    direct_enabled: Option<bool>,
    direct_protocol: Option<String>,
    direct_base_url: Option<String>,
    direct_model: Option<String>,
    direct_api_key: Option<String>,
    direct_temperature: Option<f32>,
    direct_timeout_secs: Option<u64>,
}

#[tauri::command]
fn get_snapshot(state: State<'_, ManagedStore>) -> AppSnapshot {
    let startup = platform::is_startup_enabled(&state.0.root_dir);
    state.0.snapshot(startup)
}

#[tauri::command]
fn update_config(app: AppHandle, state: State<'_, ManagedStore>, patch: ConfigPatchPayload) -> AppSnapshot {
    let mut need_health_probe = false;
    let mut new_theme: Option<String> = None;
    {
        let mut cfg = state.0.config.write().unwrap();
        if let Some(cm) = patch.channel_mode {
            if cfg.channel_mode != cm {
                cfg.channel_mode = cm;
                cfg.channel_mode_v2 = true;
                need_health_probe = true;
            }
        }
        if let Some(tid) = patch.template_id {
            cfg.template_id = tid;
        }
        if let Some(auto_app) = patch.auto_style_by_app {
            cfg.auto_style_by_app = auto_app;
        }
        if let Some(im_auto) = patch.im_auto_scene {
            cfg.im_auto_scene = im_auto;
        }
        if let Some(im_tone) = patch.im_tone_id {
            cfg.im_tone_id = im_tone;
        }
        if let Some(ci) = patch.custom_instruction {
            cfg.custom_instruction = ci.trim().to_string();
        }
        if let Some(snap_uia) = patch.auto_snap_uia {
            cfg.auto_snap_uia = snap_uia;
        }
        if let Some(vis) = patch.icon_only_visible {
            cfg.icon_only_visible = vis;
        }
        if let Some(prog) = patch.show_only_when_has_draft {
            cfg.show_only_when_has_draft = prog;
        }
        if let Some(theme) = patch.icon_color_theme {
            cfg.icon_color_theme = theme.clone();
            new_theme = Some(theme);
        }
        if let Some(en) = patch.direct_enabled {
            cfg.direct_fallback.enabled = en;
            cfg.direct_fallback.user_customized = true;
        }
        if let Some(proto) = patch.direct_protocol {
            cfg.direct_fallback.protocol = proto.trim().to_lowercase();
            cfg.direct_fallback.user_customized = true;
        }
        if let Some(url) = patch.direct_base_url {
            cfg.direct_fallback.base_url = url.trim().to_string();
            cfg.direct_fallback.user_customized = true;
        }
        if let Some(m) = patch.direct_model {
            cfg.direct_fallback.model = m.trim().to_string();
            cfg.direct_fallback.user_customized = true;
        }
        if let Some(k) = patch.direct_api_key {
            cfg.direct_fallback.api_key = k.trim().to_string();
            cfg.direct_fallback.user_customized = true;
        }
        if let Some(temp) = patch.direct_temperature {
            cfg.direct_fallback.temperature = temp.clamp(0.0, 2.0);
            cfg.direct_fallback.user_customized = true;
        }
        if let Some(tsec) = patch.direct_timeout_secs {
            cfg.direct_fallback.timeout_secs = tsec.clamp(5, 600);
            cfg.direct_fallback.user_customized = true;
        }
    }
    state.0.save_config();
    if let Some(th) = new_theme {
        let state_str = if *state.0.is_busy.read().unwrap() { "running" } else { "idle" };
        platform::update_inline_overlay_visual(&app, state_str, &th);
    }
    tray::refresh_tray(&app, &state.0);
    let _ = app.emit("store-updated", ());

    if need_health_probe {
        let st = state.0.clone();
        let ah = app.clone();
        tauri::async_runtime::spawn(async move {
            engine::probe_and_sync_health(&st).await;
            tray::refresh_tray(&ah, &st);
            let _ = ah.emit("store-updated", ());
        });
    }

    let startup = platform::is_startup_enabled(&state.0.root_dir);
    state.0.snapshot(startup)
}

// ---------------- SQLite Local Software Discovery & Check/Uncheck Commands ----------------
#[tauri::command]
async fn scan_local_apps(
    app: AppHandle,
    state: State<'_, ManagedStore>,
    keyword: String,
    filter: String,
) -> Result<Vec<SupportedAppRecord>, String> {
    let st = state.0.clone();
    let ah = app.clone();
    tokio::task::spawn_blocking(move || {
        let scanned = platform::scan_system_apps();
        let enabled_targets = st.app_db.sync_scanned_apps(&scanned);
        st.config.write().unwrap().target_processes = enabled_targets;
        st.save_config();
        tray::refresh_tray(&ah, &st);
        st.app_db.query_apps(&keyword, &filter)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn query_local_apps(
    state: State<'_, ManagedStore>,
    keyword: String,
    filter: String,
) -> Vec<SupportedAppRecord> {
    state.0.app_db.query_apps(&keyword, &filter)
}

#[tauri::command]
fn toggle_local_app(
    app: AppHandle,
    state: State<'_, ManagedStore>,
    proc_name: String,
    enabled: bool,
    keyword: String,
    filter: String,
) -> Vec<SupportedAppRecord> {
    let updated_targets = state.0.app_db.set_enabled(&proc_name, enabled);
    state.0.config.write().unwrap().target_processes = updated_targets;
    state.0.save_config();
    tray::refresh_tray(&app, &state.0);
    let _ = app.emit("store-updated", ());
    state.0.app_db.query_apps(&keyword, &filter)
}

#[tauri::command]
fn add_target_app(app: AppHandle, state: State<'_, ManagedStore>, proc_name: String) -> AppSnapshot {
    let clean = proc_name.trim().trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
    if !clean.is_empty() {
        let updated = state.0.app_db.set_enabled(&clean, true);
        state.0.config.write().unwrap().target_processes = updated;
        state.0.save_config();
        tray::refresh_tray(&app, &state.0);
        let _ = app.emit("store-updated", ());
    }
    let startup = platform::is_startup_enabled(&state.0.root_dir);
    state.0.snapshot(startup)
}

#[tauri::command]
fn remove_target_app(app: AppHandle, state: State<'_, ManagedStore>, proc_name: String) -> AppSnapshot {
    let updated = state.0.app_db.set_enabled(&proc_name, false);
    state.0.config.write().unwrap().target_processes = updated;
    state.0.save_config();
    tray::refresh_tray(&app, &state.0);
    let _ = app.emit("store-updated", ());
    let startup = platform::is_startup_enabled(&state.0.root_dir);
    state.0.snapshot(startup)
}

#[tauri::command]
fn set_app_template(
    app: AppHandle,
    state: State<'_, ManagedStore>,
    app_id: String,
    template_id: String,
) -> AppSnapshot {
    let key = app_id
        .trim()
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .to_lowercase();
    let tid = template_id.trim().to_string();
    if !key.is_empty() {
        let mut cfg = state.0.config.write().unwrap();
        if tid.is_empty() || tid == "auto" {
            cfg.app_templates.remove(&key);
        } else {
            cfg.app_templates.insert(key, tid);
        }
    }
    state.0.save_config();
    tray::refresh_tray(&app, &state.0);
    let _ = app.emit("store-updated", ());
    let startup = platform::is_startup_enabled(&state.0.root_dir);
    state.0.snapshot(startup)
}

#[tauri::command]
fn reset_app_alignment(app: AppHandle, state: State<'_, ManagedStore>, proc_name: Option<String>) -> AppSnapshot {
    {
        let mut cfg = state.0.config.write().unwrap();
        if let Some(p) = proc_name {
            cfg.app_offsets.insert(p.to_lowercase(), AppOffset::default());
        } else {
            cfg.app_offsets.clear();
        }
    }
    state.0.save_config();
    tray::refresh_tray(&app, &state.0);
    let _ = app.emit("store-updated", ());
    let startup = platform::is_startup_enabled(&state.0.root_dir);
    state.0.snapshot(startup)
}

#[tauri::command]
fn set_startup(state: State<'_, ManagedStore>, enable: bool) -> Result<bool, String> {
    platform::set_startup_enabled(&state.0.root_dir, enable)?;
    Ok(platform::is_startup_enabled(&state.0.root_dir))
}

#[tauri::command]
async fn fetch_gateway_models(
    protocol: String,
    base_url: String,
    api_key: String,
) -> Result<Vec<String>, String> {
    let cfg = DirectFallbackConfig {
        enabled: true,
        protocol,
        base_url,
        model: String::new(),
        api_key,
        temperature: 0.4,
        timeout_secs: 15,
        user_customized: true,
    };
    engine::fetch_direct_models(&cfg).await
}

#[tauri::command]
async fn test_direct_gateway(
    protocol: String,
    base_url: String,
    model: String,
    api_key: String,
    temperature: Option<f32>,
    timeout_secs: Option<u64>,
) -> Result<EnhanceResult, String> {
    let cfg = DirectFallbackConfig {
        enabled: true,
        protocol,
        base_url,
        model,
        api_key,
        temperature: temperature.unwrap_or(0.4),
        timeout_secs: timeout_secs.unwrap_or(30),
        user_customized: true,
    };
    engine::run_direct_gateway(
        "帮我写一份简洁的本周研发周报",
        "wb-agent-concise",
        "",
        None,
        &cfg,
    )
    .await
}

#[tauri::command]
async fn refresh_engine_health(app: AppHandle, state: State<'_, ManagedStore>) -> Result<AppSnapshot, String> {
    engine::probe_and_sync_health(&state.0).await;
    tray::refresh_tray(&app, &state.0);
    let _ = app.emit("store-updated", ());
    let startup = platform::is_startup_enabled(&state.0.root_dir);
    Ok(state.0.snapshot(startup))
}

#[tauri::command]
async fn sync_upstream_mcp(app: AppHandle, state: State<'_, ManagedStore>) -> Result<String, String> {
    let pkg = engine::sync_upstream_mcp_package(&state.0).await?;
    tray::refresh_tray(&app, &state.0);
    let _ = app.emit("store-updated", ());
    Ok(pkg)
}

#[tauri::command]
async fn sandbox_enhance(
    app: AppHandle,
    state: State<'_, ManagedStore>,
    draft: String,
    template_id: Option<String>,
    recipient_hint: Option<String>,
) -> Result<EnhanceResult, String> {
    let scene = recipient_hint.map(|r| platform::TargetSceneInfo {
        app_name: "微信".into(),
        is_im: true,
        recipient_hint: r,
    });
    let res = engine::execute_enhance(&state.0, &draft, template_id, scene, false).await?;
    tray::refresh_tray(&app, &state.0);
    let _ = app.emit("store-updated", ());
    Ok(res)
}

#[tauri::command]
fn open_log_folder(state: State<'_, ManagedStore>) {
    let dir = state.0.root_dir.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(&dir).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
}

#[tauri::command]
fn hide_tray_menu(app: AppHandle, return_hwnd: Option<isize>) {
    tray::hide_tray_popover(&app);
    if let Some(h) = return_hwnd {
        if h != 0 {
            platform::restore_target_focus(h);
        }
    }
}

#[tauri::command]
fn tray_menu_action(
    app: AppHandle,
    state: State<'_, ManagedStore>,
    action: String,
    return_hwnd: Option<isize>,
) {
    if action == "toggle_icon" {
        {
            let mut cfg = state.0.config.write().unwrap();
            cfg.icon_only_visible = !cfg.icon_only_visible;
        }
        state.0.save_config();
        tray::refresh_tray(&app, &state.0);
        let _ = app.emit("store-updated", ());
        return;
    }

    tray::hide_tray_popover(&app);

    if action == "run_enhance" {
        if let Some(h) = return_hwnd {
            if h != 0 {
                platform::restore_target_focus(h);
            }
        }
        run_inline_enhance_flow(app, state.0.clone());
    } else if action == "restore_original" {
        if let Some(h) = return_hwnd {
            if h != 0 {
                platform::restore_target_focus(h);
            }
        }
        restore_original_flow(app, state.0.clone());
    } else if action == "open_console" {
        open_or_focus_console(&app, 0);
    } else if action == "open_console_apps" {
        open_or_focus_console(&app, 1);
    } else if action == "quit" {
        app.exit(0);
    } else if let Some(rest) = action.strip_prefix("app_tpl:") {
        if let Some((app_key, tpl_val)) = rest.split_once(':') {
            let key = app_key.trim().to_lowercase();
            let val = tpl_val.trim();
            if !key.is_empty() {
                let mut cfg = state.0.config.write().unwrap();
                if val.is_empty() || val == "auto" {
                    cfg.app_templates.remove(&key);
                } else {
                    cfg.app_templates.insert(key, val.to_string());
                }
            }
            state.0.save_config();
            tray::refresh_tray(&app, &state.0);
            let _ = app.emit("store-updated", ());
            let _ = app.emit("apps-db-updated", ());
        }
        if let Some(h) = return_hwnd {
            if h != 0 {
                platform::restore_target_focus(h);
            }
        }
    } else if let Some(tpl_id) = action.strip_prefix("tpl:") {
        state.0.config.write().unwrap().template_id = tpl_id.to_string();
        state.0.save_config();
        tray::refresh_tray(&app, &state.0);
        let _ = app.emit("store-updated", ());
        if let Some(h) = return_hwnd {
            if h != 0 {
                platform::restore_target_focus(h);
            }
        }
    }
}

fn open_or_focus_console(app: &AppHandle, tab_idx: i32) {
    let ah = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = ah.get_webview_window("console") {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
            let _ = win.emit("switch-tab", tab_idx);
        }
    });
}

fn run_inline_enhance_flow(app: AppHandle, store: Arc<RuntimeStore>) {
    static LAST_ENHANCE_TRIGGER: std::sync::OnceLock<std::sync::Mutex<std::time::Instant>> =
        std::sync::OnceLock::new();
    let trig_lock = LAST_ENHANCE_TRIGGER
        .get_or_init(|| std::sync::Mutex::new(std::time::Instant::now() - Duration::from_secs(5)));
    if let Ok(mut last) = trig_lock.lock() {
        if last.elapsed() < Duration::from_millis(320) {
            return;
        }
        *last = std::time::Instant::now();
    }

    if *store.is_busy.read().unwrap() {
        return;
    }
    let target_hwnd = *store.last_active_target_hwnd.read().unwrap();
    if target_hwnd == 0 {
        return;
    }

    tauri::async_runtime::spawn(async move {
        if *store.is_busy.read().unwrap() {
            return;
        }
        let theme = store.config.read().unwrap().icon_color_theme.clone();
        // Switch inline sparkle to rotating loader immediately upon click/hotkey!
        platform::update_inline_overlay_visual(&app, "running", &theme);

        let cap_res = tokio::task::spawn_blocking(move || {
            let scene = platform::inspect_target_scene(target_hwnd);
            let draft = platform::capture_draft_from_target(target_hwnd)?;
            Ok::<(String, platform::TargetSceneInfo), String>((draft, scene))
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let (captured, scene_info) = match cap_res {
            Ok(pair) => pair,
            Err(_) => {
                platform::update_inline_overlay_visual(&app, "warn", &theme);
                tokio::time::sleep(Duration::from_millis(700)).await;
                let cur_th = store.config.read().unwrap().icon_color_theme.clone();
                platform::update_inline_overlay_visual(&app, "idle", &cur_th);
                return;
            }
        };

        let trimmed = captured.trim().to_string();
        if trimmed.is_empty() {
            let cur_th = store.config.read().unwrap().icon_color_theme.clone();
            platform::update_inline_overlay_visual(&app, "idle", &cur_th);
            return;
        }

        let (source_draft, variation) = {
            let prev_enh = store.snapshot_enhanced_text.read().unwrap().clone();
            let prev_orig = store.snapshot_original_draft.read().unwrap().clone();
            if !prev_enh.is_empty() && !prev_orig.is_empty() && trimmed == prev_enh.trim() {
                (prev_orig, true)
            } else {
                (trimmed.clone(), false)
            }
        };

        *store.is_busy.write().unwrap() = true;
        tray::refresh_tray(&app, &store);
        platform::update_inline_overlay_visual(&app, "running", &theme);

        let res = engine::execute_enhance(&store, &source_draft, None, Some(scene_info), variation).await;
        *store.is_busy.write().unwrap() = false;
        let cur_theme = store.config.read().unwrap().icon_color_theme.clone();

        match res {
            Ok(ok_res) => {
                let trimmed_clone = trimmed.clone();
                let user_modified = tokio::task::spawn_blocking(move || {
                    if let Some(live_now) = platform::read_current_input_fast(target_hwnd) {
                        let live_trim = live_now.trim();
                        if !live_trim.is_empty() && live_trim != trimmed_clone {
                            return true;
                        }
                    }
                    false
                })
                .await
                .unwrap_or(false);

                if !user_modified {
                    *store.snapshot_original_draft.write().unwrap() = source_draft;
                    *store.snapshot_enhanced_text.write().unwrap() = ok_res.output.clone();
                    *store.snapshot_target_hwnd.write().unwrap() = target_hwnd;

                    let out_to_write = ok_res.output.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        platform::write_text_in_place(target_hwnd, &out_to_write)
                    })
                    .await;

                    platform::update_inline_overlay_visual(&app, "success", &cur_theme);
                    tray::refresh_tray(&app, &store);
                    let _ = app.emit("store-updated", ());
                    tokio::time::sleep(Duration::from_millis(450)).await;
                }
                platform::update_inline_overlay_visual(&app, "idle", &cur_theme);
            }
            Err(_) => {
                tray::refresh_tray(&app, &store);
                let _ = app.emit("store-updated", ());
                platform::update_inline_overlay_visual(&app, "warn", &cur_theme);
                tokio::time::sleep(Duration::from_millis(750)).await;
                platform::update_inline_overlay_visual(&app, "idle", &cur_theme);
            }
        }
        tray::refresh_tray(&app, &store);
    });
}

fn restore_original_flow(app: AppHandle, store: Arc<RuntimeStore>) {
    if *store.is_busy.read().unwrap() {
        return;
    }
    let orig = store.snapshot_original_draft.read().unwrap().clone();
    let hwnd = *store.snapshot_target_hwnd.read().unwrap();
    if orig.is_empty() || hwnd == 0 {
        return;
    }
    store.snapshot_original_draft.write().unwrap().clear();
    store.snapshot_enhanced_text.write().unwrap().clear();
    tray::refresh_tray(&app, &store);
    let _ = app.emit("store-updated", ());

    tauri::async_runtime::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            platform::write_text_in_place(hwnd, &orig)
        })
        .await;
    });
}

fn main() {
    let is_silent = std::env::args().any(|a| a == "--silent" || a == "--minimized");
    if platform::try_wakeup_existing_instance(is_silent) {
        return;
    }

    let store = Arc::new(RuntimeStore::new());

    tauri::Builder::default()
        .manage(ManagedStore(store.clone()))
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            update_config,
            scan_local_apps,
            query_local_apps,
            toggle_local_app,
            add_target_app,
            remove_target_app,
            set_app_template,
            reset_app_alignment,
            set_startup,
            fetch_gateway_models,
            test_direct_gateway,
            refresh_engine_health,
            sync_upstream_mcp,
            sandbox_enhance,
            open_log_folder,
            hide_tray_menu,
            tray_menu_action
        ])
        .on_window_event(|window, event| {
            if window.label() == "console" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            } else if window.label() == "tray_menu" {
                match event {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                    tauri::WindowEvent::Focused(false) => {
                        let _ = window.hide();
                    }
                    _ => {}
                }
            } else if window.label() == "inline" {
                match event {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                    tauri::WindowEvent::Focused(true) => {
                        platform::on_inline_window_focused(window);
                    }
                    _ => {}
                }
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();

            if let Some(tm_win) = app.get_webview_window("tray_menu") {
                platform::configure_tray_menu_window(&tm_win);
            }

            tray::init_system_tray(&handle, store.clone())?;
            platform::start_inline_overlay(&handle, store.clone());

            // Startup scan: detect locally installed supported apps & auto-enable installed ones!
            {
                let st_scan = store.clone();
                let h_scan = handle.clone();
                std::thread::spawn(move || {
                    let scanned = platform::scan_system_apps();
                    let enabled_targets = st_scan.app_db.sync_scanned_apps(&scanned);
                    st_scan.config.write().unwrap().target_processes = enabled_targets;
                    st_scan.save_config();
                    tray::refresh_tray(&h_scan, &st_scan);
                    let _ = h_scan.emit("apps-db-updated", ());
                    let _ = h_scan.emit("store-updated", ());
                });
            }

            if !is_silent {
                let h_open = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(180)).await;
                    open_or_focus_console(&h_open, 0);
                });
            }

            {
                let h = handle.clone();
                let st = store.clone();
                app.listen("trigger-enhance", move |_| {
                    run_inline_enhance_flow(h.clone(), st.clone());
                });
            }
            {
                let h = handle.clone();
                let st = store.clone();
                app.listen("restore-original", move |_| {
                    restore_original_flow(h.clone(), st.clone());
                });
            }
            {
                let h = handle.clone();
                let st = store.clone();
                app.listen("open-console", move |ev| {
                    let idx: i32 = serde_json::from_str(ev.payload()).unwrap_or(0);
                    let _ = st;
                    open_or_focus_console(&h, idx);
                });
            }

            {
                let h = handle.clone();
                let st = store.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        engine::probe_and_sync_health(&st).await;
                        tray::refresh_tray(&h, &st);
                        let _ = h.emit("store-updated", ());
                        tokio::time::sleep(Duration::from_secs(300)).await;
                    }
                });
            }

            {
                let h = handle.clone();
                let st = store.clone();
                std::thread::spawn(move || {
                    let mut was_visible = false;
                    let mut last_pos = (-9999i32, -9999i32);

                    let console_hwnd = h
                        .get_webview_window("console")
                        .and_then(|w| {
                            #[cfg(target_os = "windows")]
                            {
                                w.hwnd().ok().map(|raw| raw.0 as isize)
                            }
                            #[cfg(not(target_os = "windows"))]
                            {
                                let _ = w;
                                Some(1isize)
                            }
                        })
                        .unwrap_or(0);

                    let tray_menu_hwnd = h
                        .get_webview_window("tray_menu")
                        .and_then(|w| {
                            #[cfg(target_os = "windows")]
                            {
                                w.hwnd().ok().map(|raw| raw.0 as isize)
                            }
                            #[cfg(not(target_os = "windows"))]
                            {
                                let _ = w;
                                Some(2isize)
                            }
                        })
                        .unwrap_or(0);

                    loop {
                        std::thread::sleep(Duration::from_millis(50));

                        let (icon_visible_cfg, only_has_draft) = {
                            let cfg = st.config.read().unwrap();
                            (cfg.icon_only_visible, cfg.show_only_when_has_draft)
                        };
                        let busy = *st.is_busy.read().unwrap();

                        match platform::poll_foreground_and_slot(&st, console_hwnd, tray_menu_hwnd) {
                            Some(poll) => {
                                let should_show = poll.is_target
                                    && icon_visible_cfg
                                    && (!only_has_draft || busy || poll.has_draft);

                                if should_show {
                                    if !was_visible
                                        || poll.icon_x != last_pos.0
                                        || poll.icon_y != last_pos.1
                                    {
                                        platform::update_inline_overlay_pos(
                                            &h,
                                            true,
                                            poll.icon_x,
                                            poll.icon_y,
                                        );
                                        last_pos = (poll.icon_x, poll.icon_y);
                                        was_visible = true;
                                    }
                                } else if was_visible {
                                    platform::update_inline_overlay_pos(&h, false, -2000, -2000);
                                    was_visible = false;
                                }
                            }
                            None => {}
                        }
                    }
                });
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building SparkIn Tauri application")
        .run(|app_handle, event| {
            match event {
                tauri::RunEvent::ExitRequested { api, code, .. } => {
                    if code.is_none() {
                        api.prevent_exit();
                    }
                }
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { .. } => {
                    open_or_focus_console(app_handle, 0);
                }
                _ => {
                    let _ = app_handle;
                }
            }
        });
}
