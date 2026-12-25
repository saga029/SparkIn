// Linux Platform Accessibility & Clipboard/Window Adapter (X11 / Wayland graceful support)

use crate::config::RuntimeStore;
use crate::platform::ForegroundPoll;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use tauri::{AppHandle, WebviewWindow};

pub fn setup_inline_window(_app: &AppHandle, inline_win: &WebviewWindow, _store: Arc<RuntimeStore>) {
    let _ = inline_win.set_always_on_top(true);
    let _ = inline_win.set_skip_taskbar(true);
}

pub fn poll_foreground_and_slot(store: &Arc<RuntimeStore>, _console_hwnd: isize) -> Option<ForegroundPoll> {
    let wid_out = Command::new("xdotool").arg("getactivewindow").output().ok()?;
    if !wid_out.status.success() {
        return None;
    }
    let wid_str = String::from_utf8_lossy(&wid_out.stdout).trim().to_string();
    let wid: isize = wid_str.parse().unwrap_or(0);
    if wid == 0 {
        return None;
    }

    let pid_out = Command::new("xdotool")
        .args(["getwindowpid", &wid_str])
        .output()
        .ok()?;
    let pid_str = String::from_utf8_lossy(&pid_out.stdout).trim().to_string();
    let comm_path = format!("/proc/{}/comm", pid_str);
    let proc_name = fs::read_to_string(comm_path).unwrap_or_default().trim().to_string();
    if proc_name.is_empty() || proc_name.eq_ignore_ascii_case("sparkin") {
        return None;
    }

    {
        let mut rec = store.last_recent_app.write().unwrap();
        if !rec.eq_ignore_ascii_case(&proc_name) {
            *rec = proc_name.clone();
        }
    }

    if !store.is_target_process(&proc_name) {
        return Some(ForegroundPoll {
            is_target: false,
            target_hwnd: wid,
            proc_name,
            icon_x: -2000,
            icon_y: -2000,
            has_draft: false,
        });
    }

    let geom_out = Command::new("xdotool")
        .args(["getwindowgeometry", "--shell", &wid_str])
        .output()
        .ok()?;
    let geom = String::from_utf8_lossy(&geom_out.stdout);
    let mut x = 0i32;
    let mut y = 0i32;
    let mut w = 800i32;
    let mut h = 600i32;
    for line in geom.lines() {
        if let Some(v) = line.strip_prefix("X=") { x = v.parse().unwrap_or(0); }
        if let Some(v) = line.strip_prefix("Y=") { y = v.parse().unwrap_or(0); }
        if let Some(v) = line.strip_prefix("WIDTH=") { w = v.parse().unwrap_or(800); }
        if let Some(v) = line.strip_prefix("HEIGHT=") { h = v.parse().unwrap_or(600); }
    }

    Some(ForegroundPoll {
        is_target: true,
        target_hwnd: wid,
        proc_name,
        icon_x: x + w - 90,
        icon_y: y + h - 56,
        has_draft: true,
    })
}

pub fn capture_draft_from_target(_target_hwnd: isize) -> Result<String, String> {
    let prev = read_clip();
    let _ = write_clip("__SI_EMPTY__");
    let _ = Command::new("xdotool")
        .args(["key", "--clearmodifiers", "ctrl+a", "ctrl+c", "Right"])
        .status();
    std::thread::sleep(std::time::Duration::from_millis(120));
    let cur = read_clip();
    let _ = write_clip(&prev);
    if cur.trim().is_empty() || cur == "__SI_EMPTY__" {
        return Err("输入框为空".into());
    }
    Ok(cur)
}

pub fn write_text_in_place(_target_hwnd: isize, new_text: &str) -> Result<(), String> {
    let prev = read_clip();
    write_clip(new_text)?;
    let _ = Command::new("xdotool")
        .args(["key", "--clearmodifiers", "ctrl+a", "ctrl+v"])
        .status();
    if !prev.is_empty() {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(750));
            let _ = write_clip(&prev);
        });
    }
    Ok(())
}

fn read_clip() -> String {
    if let Ok(o) = Command::new("wl-paste").arg("--no-newline").output() {
        if o.status.success() {
            return String::from_utf8_lossy(&o.stdout).to_string();
        }
    }
    Command::new("xclip")
        .args(["-selection", "clipboard", "-o"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

fn write_clip(s: &str) -> Result<(), String> {
    if let Ok(mut c) = Command::new("wl-copy").stdin(Stdio::piped()).spawn() {
        if let Some(mut sin) = c.stdin.take() { let _ = sin.write_all(s.as_bytes()); }
        if c.wait().map(|st| st.success()).unwrap_or(false) { return Ok(()); }
    }
    let mut c = Command::new("xclip")
        .args(["-selection", "clipboard"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut sin) = c.stdin.take() { let _ = sin.write_all(s.as_bytes()); }
    let _ = c.wait();
    Ok(())
}

fn desktop_entry_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".config/autostart/sparkin.desktop")
}

pub fn is_startup_enabled(_root_dir: &Path) -> bool {
    desktop_entry_path().exists()
}

pub fn set_startup_enabled(_root_dir: &Path, enable: bool) -> Result<(), String> {
    let p = desktop_entry_path();
    if !enable {
        let _ = fs::remove_file(p);
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(parent) = p.parent() { let _ = fs::create_dir_all(parent); }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=SparkIn\nExec={}\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    fs::write(p, entry).map_err(|e| e.to_string())
}
