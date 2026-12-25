use crate::app_db::ScannedApp;
use crate::config::RuntimeStore;
use std::sync::Arc;
use tauri::{AppHandle, WebviewWindow};
#[cfg(not(target_os = "windows"))]
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
#[cfg(target_os = "linux")]
use tauri::PhysicalPosition;
#[cfg(target_os = "macos")]
use tauri::LogicalPosition;
#[cfg(not(target_os = "windows"))]
use serde_json::json;

#[cfg(target_os = "windows")]
mod windows_impl;
#[cfg(target_os = "macos")]
mod macos_impl;
#[cfg(target_os = "linux")]
mod linux_impl;

#[derive(Debug, Clone)]
pub struct ForegroundPoll {
    pub is_target: bool,
    #[allow(dead_code)]
    pub target_hwnd: isize,
    #[allow(dead_code)]
    pub proc_name: String,
    pub icon_x: i32,
    pub icon_y: i32,
    pub has_draft: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TargetSceneInfo {
    pub app_name: String,
    pub is_im: bool,
    pub recipient_hint: String,
}

pub fn is_im_process_name(proc_name: &str) -> bool {
    let lower = proc_name
        .trim()
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .to_lowercase();
    matches!(
        lower.as_str(),
        "weixin"
            | "wechat"
            | "wxwork"
            | "feishu"
            | "lark"
            | "dingtalk"
            | "slack"
            | "qq"
            | "tim"
            | "telegram"
            | "teams"
            | "ms-teams"
            | "discord"
            | "mattermost"
    )
}

pub fn inspect_target_scene(target_hwnd: isize) -> TargetSceneInfo {
    #[cfg(target_os = "windows")]
    return windows_impl::inspect_target_scene(target_hwnd);

    #[cfg(target_os = "macos")]
    return macos_impl::inspect_target_scene(target_hwnd);

    #[cfg(target_os = "linux")]
    {
        let _ = target_hwnd;
        TargetSceneInfo::default()
    }
}

pub fn start_inline_overlay(app: &AppHandle, store: Arc<RuntimeStore>) {
    #[cfg(target_os = "windows")]
    windows_impl::start_native_inline_overlay(app.clone(), store);

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(inline_win) = WebviewWindowBuilder::new(app, "inline", WebviewUrl::App("inline.html".into()))
            .title("SparkIn Inline")
            .inner_size(36.0, 36.0)
            .position(-2000.0, -2000.0)
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .visible(false)
            .build()
        {
            #[cfg(target_os = "macos")]
            macos_impl::setup_inline_window(app, &inline_win, store);
            #[cfg(target_os = "linux")]
            linux_impl::setup_inline_window(app, &inline_win, store);
        }
    }
}

pub fn update_inline_overlay_pos(app: &AppHandle, visible: bool, x: i32, y: i32) {
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        windows_impl::post_inline_pos(visible, x, y);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let ah = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = ah.get_webview_window("inline") {
                if visible {
                    #[cfg(target_os = "macos")]
                    let _ = w.set_position(LogicalPosition::new(x as f64, y as f64));
                    #[cfg(target_os = "linux")]
                    let _ = w.set_position(PhysicalPosition::new(x, y));
                    let _ = w.show();
                } else {
                    let _ = w.hide();
                }
            }
        });
    }
}

pub fn update_inline_overlay_visual(app: &AppHandle, state: &str, theme: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        windows_impl::post_inline_visual(state, theme);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = app.emit(
            "inline-state",
            json!({ "state": state, "theme": theme }),
        );
        let ah = app.clone();
        let st_owned = state.to_string();
        let th_owned = theme.to_string();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = ah.get_webview_window("inline") {
                let js = format!(
                    "window.__applyInlineState && window.__applyInlineState({:?}, {:?});",
                    st_owned, th_owned
                );
                let _ = w.eval(&js);
            }
        });
    }
}

pub fn poll_foreground_and_slot(
    store: &Arc<RuntimeStore>,
    console_hwnd: isize,
    tray_menu_hwnd: isize,
) -> Option<ForegroundPoll> {
    #[cfg(target_os = "windows")]
    return windows_impl::poll_foreground_and_slot(store, console_hwnd, tray_menu_hwnd);

    #[cfg(target_os = "macos")]
    {
        let _ = tray_menu_hwnd;
        return macos_impl::poll_foreground_and_slot(store, console_hwnd);
    }

    #[cfg(target_os = "linux")]
    {
        let _ = tray_menu_hwnd;
        return linux_impl::poll_foreground_and_slot(store, console_hwnd);
    }
}

pub fn capture_draft_from_target(target_hwnd: isize) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    return windows_impl::capture_draft_from_target(target_hwnd);

    #[cfg(target_os = "macos")]
    return macos_impl::capture_draft_from_target(target_hwnd);

    #[cfg(target_os = "linux")]
    return linux_impl::capture_draft_from_target(target_hwnd);
}

pub fn write_text_in_place(target_hwnd: isize, new_text: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    return windows_impl::write_text_in_place(target_hwnd, new_text);

    #[cfg(target_os = "macos")]
    return macos_impl::write_text_in_place(target_hwnd, new_text);

    #[cfg(target_os = "linux")]
    return linux_impl::write_text_in_place(target_hwnd, new_text);
}

pub fn read_current_input_fast(target_hwnd: isize) -> Option<String> {
    #[cfg(target_os = "windows")]
    return windows_impl::read_current_input_fast(target_hwnd);

    #[cfg(target_os = "macos")]
    return macos_impl::read_current_input_fast(target_hwnd);

    #[cfg(target_os = "linux")]
    {
        let _ = target_hwnd;
        None
    }
}

pub fn is_startup_enabled(root_dir: &std::path::Path) -> bool {
    #[cfg(target_os = "windows")]
    return windows_impl::is_startup_enabled(root_dir);

    #[cfg(target_os = "macos")]
    return macos_impl::is_startup_enabled(root_dir);

    #[cfg(target_os = "linux")]
    return linux_impl::is_startup_enabled(root_dir);
}

pub fn set_startup_enabled(root_dir: &std::path::Path, enable: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    return windows_impl::set_startup_enabled(root_dir, enable);

    #[cfg(target_os = "macos")]
    return macos_impl::set_startup_enabled(root_dir, enable);

    #[cfg(target_os = "linux")]
    return linux_impl::set_startup_enabled(root_dir, enable);
}

pub fn try_wakeup_existing_instance(silent: bool) -> bool {
    #[cfg(target_os = "windows")]
    return windows_impl::try_wakeup_existing_instance(silent);
    #[cfg(not(target_os = "windows"))]
    {
        let _ = silent;
        false
    }
}

pub fn promote_tray_icon_if_supported() {
    #[cfg(target_os = "windows")]
    windows_impl::promote_tray_icon_win11();
}

pub fn system_tray_icon_size() -> usize {
    #[cfg(target_os = "windows")]
    return windows_impl::get_tray_icon_pixel_size();
    #[cfg(not(target_os = "windows"))]
    return 32;
}

pub fn configure_tray_menu_window(win: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows_impl::configure_tray_menu_window(win);
    #[cfg(not(target_os = "windows"))]
    let _ = win;
}

pub fn on_inline_window_focused(win: &tauri::Window) {
    #[cfg(target_os = "macos")]
    macos_impl::on_inline_window_focused(win);
    #[cfg(not(target_os = "macos"))]
    let _ = win;
}

pub fn focus_popup_window(win: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    windows_impl::focus_popup_window(win);
    #[cfg(not(target_os = "windows"))]
    let _ = win;
}

pub fn restore_target_focus(target_hwnd: isize) {
    #[cfg(target_os = "windows")]
    windows_impl::restore_target_focus(target_hwnd);
    #[cfg(target_os = "macos")]
    macos_impl::restore_target_focus(target_hwnd);
    #[cfg(target_os = "linux")]
    let _ = target_hwnd;
}

pub fn active_foreground_app(store: &Arc<RuntimeStore>) -> (isize, String) {
    #[cfg(target_os = "windows")]
    return windows_impl::get_active_foreground_app(store);
    #[cfg(target_os = "macos")]
    return macos_impl::active_foreground_app(store);
    #[cfg(target_os = "linux")]
    {
        let recent = store.last_recent_app.read().unwrap().clone();
        let hwnd = *store.last_active_target_hwnd.read().unwrap();
        (hwnd, recent)
    }
}

pub fn work_area_bounds() -> (i32, i32, i32, i32) {
    #[cfg(target_os = "windows")]
    return windows_impl::get_work_area_bounds();
    #[cfg(not(target_os = "windows"))]
    return (0, 0, 1920, 1040);
}

pub fn scan_system_apps() -> Vec<ScannedApp> {
    #[cfg(target_os = "windows")]
    return windows_impl::scan_windows_local_apps();

    #[cfg(target_os = "macos")]
    {
        let mut running_names = std::collections::HashSet::new();
        let mut out = Vec::new();
        if let Ok(ps_out) = std::process::Command::new("ps").args(["-axo", "comm="]).output() {
            for line in String::from_utf8_lossy(&ps_out.stdout).lines() {
                let trimmed = line.trim();
                // Skip nested Helper.app renderer/GPU sub-bundles so only real top-level apps mark running
                if trimmed.contains(".app/Contents/Frameworks/") {
                    continue;
                }
                if let Some(app_idx) = trimmed.find(".app/Contents/MacOS/") {
                    let before = &trimmed[..app_idx];
                    if let Some(bundle_stem) = before.rsplit('/').next() {
                        if !bundle_stem.is_empty() {
                            running_names.insert(bundle_stem.to_lowercase());
                            out.push(ScannedApp {
                                process_name: bundle_stem.to_string(),
                                display_name: bundle_stem.to_string(),
                                exe_path: format!("{}.app", before),
                                source: "process_bundle".into(),
                                is_running: true,
                            });
                        }
                    }
                }
                if let Some(base) = trimmed.rsplit('/').next() {
                    if !base.is_empty() && !base.eq_ignore_ascii_case("Electron") {
                        running_names.insert(base.to_lowercase());
                        out.push(ScannedApp {
                            process_name: base.to_string(),
                            display_name: base.to_string(),
                            exe_path: trimmed.to_string(),
                            source: "process".into(),
                            is_running: true,
                        });
                    }
                }
            }
        }

        let mut dirs = vec![
            std::path::PathBuf::from("/Applications"),
            std::path::PathBuf::from("/System/Applications"),
        ];
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(std::path::PathBuf::from(home).join("Applications"));
        }

        for dir in dirs {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("app") {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            let is_running = running_names.contains(&stem.to_lowercase());
                            out.push(ScannedApp {
                                process_name: stem.to_string(),
                                display_name: stem.to_string(),
                                exe_path: p.to_string_lossy().to_string(),
                                source: "applications".into(),
                                is_running,
                            });
                        }
                    }
                }
            }
        }
        return out;
    }

    #[cfg(target_os = "linux")]
    {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir("/usr/share/applications") {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("desktop") {
                    if let Ok(raw) = std::fs::read_to_string(&p) {
                        let mut name = String::new();
                        let mut exec = String::new();
                        for line in raw.lines() {
                            if name.is_empty() && line.starts_with("Name=") {
                                name = line[5..].trim().to_string();
                            } else if exec.is_empty() && line.starts_with("Exec=") {
                                exec = line[5..]
                                    .split_whitespace()
                                    .next()
                                    .unwrap_or("")
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or("")
                                    .to_string();
                            }
                        }
                        if !exec.is_empty() {
                            out.push(ScannedApp {
                                process_name: exec.clone(),
                                display_name: if name.is_empty() { exec } else { name },
                                exe_path: p.to_string_lossy().to_string(),
                                source: "desktop".into(),
                                is_running: false,
                            });
                        }
                    }
                }
            }
        }
        return out;
    }
}
