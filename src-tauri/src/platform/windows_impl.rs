// Windows Native Platform Implementation in Pure Rust (windows-rs 0.58)
// - Dedicated Win32 Layered 36x36 Vector Window (UpdateLayeredWindow) on its own Win32 message thread:
//   * Zero WebView2 child HWND cross-process conflicts, zero Mutex held across Win32 calls (0% deadlock!)
//   * True WS_EX_NOACTIVATE + MA_NOACTIVATE (never steals focus from Antigravity / Codex / Orca)
//   * 4x4 supersampled vector rendering: zero background fill, zero hover highlight, zero tooltip,
//     single 60fps rotating arc loader, same-color completion checkmark, reliable 23px invisible alpha hit target
// - Throttled COM IUIAutomation composer discovery & sibling toolbar (Button + Image) slot alignment
// - Direct UIA ValuePattern read + transcript guard + hardware SendInput paste + delayed clipboard restoration
// - Thread-affine Alt+E & global Ctrl+Alt+E hotkeys + Win11 taskbar tray icon promotion

use crate::app_db::ScannedApp;
use crate::config::{AppOffset, RuntimeStore};
use crate::platform::{is_im_process_name, ForegroundPoll, TargetSceneInfo};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use tauri::{AppHandle, Emitter, WebviewWindow};
use windows::core::{w, BSTR, PWSTR};
use windows::Win32::Foundation::{
    COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_EXPAND_SZ,
    REG_SZ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTreeWalker, IUIAutomationValuePattern, TreeScope_Descendants,
    UIA_ButtonControlTypeId, UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId,
    UIA_CustomControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_GroupControlTypeId, UIA_ImageControlTypeId, UIA_ListControlTypeId,
    UIA_ListItemControlTypeId, UIA_MenuBarControlTypeId, UIA_MenuControlTypeId,
    UIA_MenuItemControlTypeId, UIA_TextPatternId, UIA_ToolBarControlTypeId,
    UIA_ToolTipControlTypeId, UIA_ValuePatternId, UIA_WindowControlTypeId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, RegisterHotKey, ReleaseCapture, SendInput, SetCapture,
    UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOD_ALT,
    MOD_CONTROL, MOD_NOREPEAT, VIRTUAL_KEY, VK_A, VK_C, VK_CONTROL, VK_MENU, VK_RIGHT, VK_SHIFT,
    VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, FindWindowW, GetAncestor,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, KillTimer, LoadCursorW, PostMessageW, RegisterClassExW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, TranslateMessage, UpdateLayeredWindow, WindowFromPoint, GA_ROOT,
    GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV, HWND_TOP, HWND_TOPMOST, IDC_HAND, MA_NOACTIVATE, MSG,
    SM_CXSCREEN, SM_CXSMICON, SM_CYSCREEN, SPI_GETWORKAREA, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA, WM_APP, WM_HOTKEY, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const HOTKEY_ID_ALT_E: i32 = 9101;
const HOTKEY_ID_CTRL_ALT_E: i32 = 9102;
const TIMER_ID_SPINNER: usize = 7001;
const CF_UNICODETEXT: u32 = 13;
const BTN_SIZE_PX: f64 = 28.0;
const WIN_BOX_PX: i32 = 36;

// Custom async PostMessage commands to the dedicated inline overlay thread (zero SendMessage blocking!)
const WM_APP_POS: u32 = WM_APP + 10; // wparam = 1 (show) or 0 (hide), lparam = packed (x, y)
const WM_APP_VISUAL: u32 = WM_APP + 11;
const WM_APP_ALT_E: u32 = WM_APP + 12; // wparam = 1 (enable) or 0 (disable)
const WM_APP_OPEN_CONSOLE: u32 = WM_APP + 13;
const WM_APP_ZORDER: u32 = WM_APP + 14; // wparam = target_hwnd to float directly above (non-topmost!)

// Lock-free cross-thread atomics
static INLINE_HWND: AtomicIsize = AtomicIsize::new(0);
static INLINE_DRAGGING: AtomicBool = AtomicBool::new(false);
static ALT_E_DESIRED: AtomicBool = AtomicBool::new(false);
// 0 = idle, 1 = running, 2 = success, 3 = warn
static VISUAL_STATE: AtomicU8 = AtomicU8::new(0);
// 0 = violet, 1 = cyan, 2 = slate
static VISUAL_THEME: AtomicU8 = AtomicU8::new(0);
static CURRENT_TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static CURRENT_TARGET_PROC: OnceLock<Mutex<String>> = OnceLock::new();

fn target_proc_lock() -> &'static Mutex<String> {
    CURRENT_TARGET_PROC.get_or_init(|| Mutex::new(String::new()))
}

struct SharedHandles {
    app: AppHandle,
    store: Arc<RuntimeStore>,
}

static SHARED_HANDLES: OnceLock<SharedHandles> = OnceLock::new();

// Thread-local UI state strictly owned by the dedicated inline overlay Win32 thread (zero Mutex re-entrancy!)
struct OverlayThreadLocal {
    mouse_down: bool,
    dragging: bool,
    start_cursor: POINT,
    start_win_pos: (i32, i32),
    visible: bool,
    last_xy: (i32, i32),
    alt_e_registered: bool,
    spinner_timer_on: bool,
    spinner_angle: f32,
}

thread_local! {
    static TL_STATE: RefCell<OverlayThreadLocal> = RefCell::new(OverlayThreadLocal {
        mouse_down: false,
        dragging: false,
        start_cursor: POINT { x: 0, y: 0 },
        start_win_pos: (-2000, -2000),
        visible: false,
        last_xy: (-2000, -2000),
        alt_e_registered: false,
        spinner_timer_on: false,
        spinner_angle: 0.0,
    });
}

fn pack_xy(x: i32, y: i32) -> LPARAM {
    let ux = (x as i16 as u16) as usize;
    let uy = (y as i16 as u16) as usize;
    LPARAM(((uy << 16) | ux) as isize)
}

fn unpack_xy(lp: LPARAM) -> (i32, i32) {
    let raw = lp.0 as usize;
    let x = (raw & 0xFFFF) as u16 as i16 as i32;
    let y = ((raw >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

pub fn start_native_inline_overlay(app: AppHandle, store: Arc<RuntimeStore>) {
    let init_theme = store.config.read().unwrap().icon_color_theme.clone();
    set_theme_atomic(&init_theme);
    let _ = SHARED_HANDLES.set(SharedHandles { app, store });

    std::thread::spawn(|| unsafe {
        let class_name = w!("SparkInInlineLayeredWnd");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: HINSTANCE::default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        // Non-topmost layered window: floats strictly 1 layer above target_hwnd via relative Z-Order,
        // so Windows natively renders IME candidate boxes, browser popups/suggestions, context menus,
        // and system flyouts ON TOP of SparkIn with zero global TOPMOST interference!
        let ex_style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(hwnd) = CreateWindowExW(
            ex_style,
            class_name,
            w!("SparkIn Inline"),
            WS_POPUP,
            -2000,
            -2000,
            WIN_BOX_PX,
            WIN_BOX_PX,
            HWND(null_mut()),
            None,
            HINSTANCE::default(),
            None,
        ) else {
            return;
        };

        INLINE_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

        // Register global fallback Ctrl+Alt+E on the exact thread that owns hwnd
        let _ = RegisterHotKey(
            hwnd,
            HOTKEY_ID_CTRL_ALT_E,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            0x45, // 'E'
        );

        paint_layered_sparkle(hwnd, 0.0);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND(null_mut()), 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

fn set_theme_atomic(theme: &str) {
    let code = match theme {
        "cyan" => 1,
        "slate" => 2,
        _ => 0,
    };
    VISUAL_THEME.store(code, Ordering::Relaxed);
}

pub fn post_inline_visual(state: &str, theme: &str) {
    let st_code = match state {
        "running" => 1,
        "success" => 2,
        "warn" => 3,
        _ => 0,
    };
    VISUAL_STATE.store(st_code, Ordering::SeqCst);
    set_theme_atomic(theme);
    let h = INLINE_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_APP_VISUAL, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn post_inline_pos(visible: bool, x: i32, y: i32) {
    let h = INLINE_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(h as *mut _),
                WM_APP_POS,
                WPARAM(if visible { 1 } else { 0 }),
                pack_xy(x, y),
            );
        }
    }
}

fn request_alt_e_hotkey(enable: bool) {
    let prev = ALT_E_DESIRED.swap(enable, Ordering::SeqCst);
    if prev != enable {
        let h = INLINE_HWND.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(h as *mut _),
                    WM_APP_ALT_E,
                    WPARAM(if enable { 1 } else { 0 }),
                    LPARAM(0),
                );
            }
        }
    }
}

unsafe fn place_inline_relative_to_target(
    inline_hwnd: HWND,
    target_hwnd_raw: isize,
    nx: i32,
    ny: i32,
    move_xy: bool,
) {
    let mut flags = SWP_NOACTIVATE | SWP_NOSIZE;
    if !move_xy {
        flags |= SWP_NOMOVE;
    }
    if target_hwnd_raw == 0 {
        if move_xy {
            let _ = SetWindowPos(inline_hwnd, HWND(null_mut()), nx, ny, 0, 0, flags | SWP_NOZORDER);
        }
        return;
    }
    let target = HWND(target_hwnd_raw as *mut _);
    let target_ex = GetWindowLongPtrW(target, GWL_EXSTYLE) as u32;
    let target_is_topmost = (target_ex & WS_EX_TOPMOST.0) != 0;

    let prev = GetWindow(target, GW_HWNDPREV).unwrap_or_default();
    if prev.0 == inline_hwnd.0 {
        if move_xy {
            let _ = SetWindowPos(inline_hwnd, HWND(null_mut()), nx, ny, 0, 0, flags | SWP_NOZORDER);
        }
        return;
    }

    let insert_after = if target_is_topmost {
        HWND_TOPMOST
    } else if !prev.0.is_null() {
        let prev_ex = GetWindowLongPtrW(prev, GWL_EXSTYLE) as u32;
        if (prev_ex & WS_EX_TOPMOST.0) != 0 {
            HWND_TOP
        } else {
            prev
        }
    } else {
        HWND_TOP
    };

    let _ = SetWindowPos(inline_hwnd, insert_after, nx, ny, 0, 0, flags);
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),

        WM_SETCURSOR => {
            if let Ok(cur) = LoadCursorW(HINSTANCE::default(), IDC_HAND) {
                let _ = SetCursor(cur);
            }
            LRESULT(1)
        }

        WM_APP_ZORDER => {
            let (is_dragging, cur_vis, cur_xy) = TL_STATE.with(|tl| {
                let s = tl.borrow();
                (s.dragging, s.visible, s.last_xy)
            });
            if !is_dragging && cur_vis {
                let t_hwnd = wparam.0 as isize;
                place_inline_relative_to_target(hwnd, t_hwnd, cur_xy.0, cur_xy.1, false);
            }
            LRESULT(0)
        }

        WM_APP_POS => {
            let want_vis = wparam.0 != 0;
            let (nx, ny) = unpack_xy(lparam);
            let (is_dragging, cur_vis, cur_xy) = TL_STATE.with(|tl| {
                let s = tl.borrow();
                (s.dragging, s.visible, s.last_xy)
            });

            if !is_dragging {
                if want_vis {
                    let moved = nx != cur_xy.0 || ny != cur_xy.1;
                    if moved {
                        TL_STATE.with(|tl| tl.borrow_mut().last_xy = (nx, ny));
                    }
                    let t_hwnd = CURRENT_TARGET_HWND.load(Ordering::Relaxed);
                    if !cur_vis {
                        TL_STATE.with(|tl| tl.borrow_mut().visible = true);
                        let angle = TL_STATE.with(|tl| tl.borrow().spinner_angle);
                        paint_layered_sparkle(hwnd, angle);
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        place_inline_relative_to_target(hwnd, t_hwnd, nx, ny, true);
                    } else {
                        place_inline_relative_to_target(hwnd, t_hwnd, nx, ny, moved);
                    }
                } else if cur_vis {
                    TL_STATE.with(|tl| tl.borrow_mut().visible = false);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
            LRESULT(0)
        }

        WM_APP_VISUAL => {
            let st = VISUAL_STATE.load(Ordering::SeqCst);
            let timer_on = TL_STATE.with(|tl| tl.borrow().spinner_timer_on);
            if st == 1 && !timer_on {
                TL_STATE.with(|tl| tl.borrow_mut().spinner_timer_on = true);
                let _ = SetTimer(hwnd, TIMER_ID_SPINNER, 20, None);
            } else if st != 1 && timer_on {
                TL_STATE.with(|tl| {
                    let mut b = tl.borrow_mut();
                    b.spinner_timer_on = false;
                    b.spinner_angle = 0.0;
                });
                let _ = KillTimer(hwnd, TIMER_ID_SPINNER);
            }
            let angle = TL_STATE.with(|tl| tl.borrow().spinner_angle);
            paint_layered_sparkle(hwnd, angle);
            LRESULT(0)
        }

        WM_TIMER => {
            if wparam.0 == TIMER_ID_SPINNER {
                let angle = TL_STATE.with(|tl| {
                    let mut b = tl.borrow_mut();
                    b.spinner_angle = (b.spinner_angle + 0.22) % std::f32::consts::TAU;
                    b.spinner_angle
                });
                paint_layered_sparkle(hwnd, angle);
            }
            LRESULT(0)
        }

        WM_APP_ALT_E => {
            let enable = wparam.0 != 0;
            let cur_reg = TL_STATE.with(|tl| tl.borrow().alt_e_registered);
            if enable && !cur_reg {
                let ok = RegisterHotKey(
                    hwnd,
                    HOTKEY_ID_ALT_E,
                    HOT_KEY_MODIFIERS(MOD_ALT.0 | MOD_NOREPEAT.0),
                    0x45,
                )
                .is_ok();
                TL_STATE.with(|tl| tl.borrow_mut().alt_e_registered = ok);
            } else if !enable && cur_reg {
                let _ = UnregisterHotKey(hwnd, HOTKEY_ID_ALT_E);
                TL_STATE.with(|tl| tl.borrow_mut().alt_e_registered = false);
            }
            LRESULT(0)
        }

        WM_HOTKEY => {
            let id = wparam.0 as i32;
            if id == HOTKEY_ID_ALT_E || id == HOTKEY_ID_CTRL_ALT_E {
                if let Some(sh) = SHARED_HANDLES.get() {
                    let _ = sh.app.emit("trigger-enhance", ());
                }
            }
            LRESULT(0)
        }

        WM_LBUTTONDOWN => {
            let busy = SHARED_HANDLES
                .get()
                .map(|sh| *sh.store.is_busy.read().unwrap())
                .unwrap_or(false);
            if !busy {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                // Borrow ends BEFORE SetCapture (zero re-entrancy borrow panic!)
                TL_STATE.with(|tl| {
                    let mut b = tl.borrow_mut();
                    b.mouse_down = true;
                    b.dragging = false;
                    b.start_cursor = pt;
                    b.start_win_pos = (wr.left, wr.top);
                });
                let _ = SetCapture(hwnd);
            }
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            let (md, was_drag, sc, sw) = TL_STATE.with(|tl| {
                let b = tl.borrow();
                (b.mouse_down, b.dragging, b.start_cursor, b.start_win_pos)
            });
            if md {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let dx = pt.x - sc.x;
                let dy = pt.y - sc.y;
                let mut now_drag = was_drag;
                if !now_drag && (dx.abs() > 5 || dy.abs() > 5) {
                    now_drag = true;
                    INLINE_DRAGGING.store(true, Ordering::SeqCst);
                    TL_STATE.with(|tl| tl.borrow_mut().dragging = true);
                }
                if now_drag {
                    let nx = sw.0 + dx;
                    let ny = sw.1 + dy;
                    TL_STATE.with(|tl| tl.borrow_mut().last_xy = (nx, ny));
                    let _ = SetWindowPos(
                        hwnd,
                        HWND(null_mut()),
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            LRESULT(0)
        }

        WM_LBUTTONUP => {
            let (md, was_drag) = TL_STATE.with(|tl| {
                let mut b = tl.borrow_mut();
                let res = (b.mouse_down, b.dragging);
                b.mouse_down = false;
                b.dragging = false;
                res
            });
            INLINE_DRAGGING.store(false, Ordering::SeqCst);

            if md {
                // Borrow already dropped BEFORE ReleaseCapture()!
                let _ = ReleaseCapture();

                if was_drag {
                    let t_hwnd = CURRENT_TARGET_HWND.load(Ordering::SeqCst);
                    let proc_name = target_proc_lock().lock().map(|s| s.clone()).unwrap_or_default();
                    if t_hwnd != 0 && !proc_name.is_empty() {
                        let mut target_wr = RECT::default();
                        let mut self_wr = RECT::default();
                        if GetWindowRect(HWND(t_hwnd as *mut _), &mut target_wr).is_ok()
                            && GetWindowRect(hwnd, &mut self_wr).is_ok()
                        {
                            let right_off = (target_wr.right - (self_wr.right - 4)).max(8) as f64;
                            let bottom_off = (target_wr.bottom - (self_wr.bottom - 4)).max(8) as f64;
                            if let Some(sh) = SHARED_HANDLES.get() {
                                if let Ok(mut cfg) = sh.store.config.write() {
                                    cfg.app_offsets.insert(
                                        proc_name.to_lowercase(),
                                        AppOffset {
                                            right_offset: right_off,
                                            bottom_offset: bottom_off,
                                            custom_dragged: true,
                                        },
                                    );
                                }
                                sh.store.save_config();
                                let _ = sh.app.emit("store-updated", ());
                            }
                        }
                    }
                } else if let Some(sh) = SHARED_HANDLES.get() {
                    if !*sh.store.is_busy.read().unwrap() {
                        let _ = sh.app.emit("trigger-enhance", ());
                    }
                }
            }
            LRESULT(0)
        }

        WM_APP_OPEN_CONSOLE => {
            if let Some(sh) = SHARED_HANDLES.get() {
                let _ = sh.app.emit("open-console", 0i32);
            }
            LRESULT(0)
        }

        WM_RBUTTONUP => {
            // Right-clicking the inline sparkle restores original draft in 1 click if a snapshot exists (no popup menu!)
            if let Some(sh) = SHARED_HANDLES.get() {
                let has_snap = !sh.store.snapshot_original_draft.read().unwrap().is_empty();
                if has_snap {
                    let _ = sh.app.emit("restore-original", ());
                }
            }
            LRESULT(0)
        }

        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 4x4 Supersampled Anti-Aliased Vector Renderer for the 36x36 Per-Pixel Alpha Layered Window
unsafe fn paint_layered_sparkle(hwnd: HWND, spinner_angle: f32) {
    let state = VISUAL_STATE.load(Ordering::Relaxed);
    let theme = VISUAL_THEME.load(Ordering::Relaxed);

    let (c1, c2): ([f32; 3], [f32; 3]) = if state == 3 {
        // Warn amber
        ([251.0, 191.0, 36.0], [245.0, 158.0, 11.0])
    } else {
        match theme {
            1 => ([56.0, 189.0, 248.0], [59.0, 130.0, 246.0]),   // Cyan
            2 => ([148.0, 163.0, 184.0], [148.0, 163.0, 184.0]), // Slate
            _ => ([155.0, 123.0, 252.0], [108.0, 118.0, 246.0]), // Brightened Violet (#9B7BFC -> #6C76F6)
        }
    };

    let sz = WIN_BOX_PX as usize;
    let mut bgra = [0u8; 36 * 36 * 4];

    for py in 0..sz {
        for px in 0..sz {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = px as f32 + (sx as f32 + 0.5) * 0.25;
                    let fy = py as f32 + (sy as f32 + 0.5) * 0.25;
                    // Map centered 17.5x17.5 region inside 36x36 into 24x24 vector viewBox
                    let vx = (fx - 18.0) * (24.0 / 17.5) + 12.0;
                    let vy = (fy - 18.0) * (24.0 / 17.5) + 12.0;

                    let inside = match state {
                        1 => hit_single_spinner_arc(vx, vy, spinner_angle),
                        2 => hit_checkmark(vx, vy),
                        _ => hit_three_sparkles(vx, vy),
                    };
                    if inside {
                        hits += 1;
                    }
                }
            }

            let idx = (py * sz + px) * 4;
            let cov = (hits as f32) / 16.0;
            if cov > 0.0 {
                let t = (((px + py) as f32 - 16.0) / 36.0).clamp(0.0, 1.0);
                let r = c1[0] * (1.0 - t) + c2[0] * t;
                let g = c1[1] * (1.0 - t) + c2[1] * t;
                let b = c1[2] * (1.0 - t) + c2[2] * t;
                let a = (cov * 255.0).round().clamp(2.0, 255.0);
                let af = a / 255.0;
                // Premultiplied BGRA for Win32 UpdateLayeredWindow (AC_SRC_ALPHA)
                bgra[idx] = (b * af) as u8;
                bgra[idx + 1] = (g * af) as u8;
                bgra[idx + 2] = (r * af) as u8;
                bgra[idx + 3] = a as u8;
            } else {
                // Invisible alpha=2 hit target inside central r<=11.5px circle so clicks between star tips register reliably
                let dx = (px as f32 + 0.5) - 18.0;
                let dy = (py as f32 + 0.5) - 18.0;
                if dx * dx + dy * dy <= 11.5 * 11.5 {
                    bgra[idx + 3] = 2;
                }
            }
        }
    }

    let hdc_screen = GetDC(HWND(null_mut()));
    let hdc_mem = CreateCompatibleDC(hdc_screen);

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: WIN_BOX_PX,
            biHeight: -WIN_BOX_PX, // Top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut core::ffi::c_void = null_mut();
    if let Ok(hbmp) = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, HANDLE::default(), 0) {
        if !bits_ptr.is_null() {
            copy_nonoverlapping(bgra.as_ptr(), bits_ptr as *mut u8, bgra.len());
            let old_obj = SelectObject(hdc_mem, hbmp);

            let size = SIZE {
                cx: WIN_BOX_PX,
                cy: WIN_BOX_PX,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: 0x00, // AC_SRC_OVER
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 0x01, // AC_SRC_ALPHA
            };

            let _ = UpdateLayeredWindow(
                hwnd,
                hdc_screen,
                None,
                Some(&size),
                hdc_mem,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );

            let _ = SelectObject(hdc_mem, old_obj);
        }
        let _ = DeleteObject(hbmp);
    }

    let _ = DeleteDC(hdc_mem);
    let _ = ReleaseDC(HWND(null_mut()), hdc_screen);
}

#[inline]
fn hit_astroid_star(vx: f32, vy: f32, cx: f32, cy: f32, r: f32) -> bool {
    let ax = (vx - cx).abs() / r;
    let ay = (vy - cy).abs() / r;
    if ax > 1.0 || ay > 1.0 {
        return false;
    }
    ax.powf(0.56) + ay.powf(0.56) <= 1.0
}

#[inline]
fn hit_three_sparkles(vx: f32, vy: f32) -> bool {
    hit_astroid_star(vx, vy, 10.3, 10.0, 7.7)
        || hit_astroid_star(vx, vy, 18.6, 17.2, 3.7)
        || hit_astroid_star(vx, vy, 18.5, 5.0, 2.5)
}

#[inline]
fn hit_single_spinner_arc(vx: f32, vy: f32, angle: f32) -> bool {
    let dx = vx - 12.0;
    let dy = vy - 12.0;
    let r = (dx * dx + dy * dy).sqrt();
    let rad = 8.4f32;
    let half_w = 1.25f32;
    if (r - rad).abs() > half_w + 0.2 {
        return false;
    }
    let mut theta = dy.atan2(dx) - angle;
    while theta < 0.0 {
        theta += std::f32::consts::TAU;
    }
    while theta >= std::f32::consts::TAU {
        theta -= std::f32::consts::TAU;
    }
    let sweep = 4.65f32; // ~266 deg single rotating arc
    if theta <= sweep {
        return (r - rad).abs() <= half_w;
    }
    // Rounded endcaps at 0 and sweep
    let c0x = rad * angle.cos();
    let c0y = rad * angle.sin();
    if (dx - c0x).powi(2) + (dy - c0y).powi(2) <= half_w * half_w {
        return true;
    }
    let end_a = angle + sweep;
    let c1x = rad * end_a.cos();
    let c1y = rad * end_a.sin();
    (dx - c1x).powi(2) + (dy - c1y).powi(2) <= half_w * half_w
}

#[inline]
fn dist_sq_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1e-5 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (ax + t * vx);
    let dy = py - (ay + t * vy);
    dx * dx + dy * dy
}

#[inline]
fn hit_checkmark(vx: f32, vy: f32) -> bool {
    let hw_sq = 1.32f32 * 1.32f32;
    dist_sq_to_segment(vx, vy, 5.0, 12.5, 9.8, 17.2) <= hw_sq
        || dist_sq_to_segment(vx, vy, 9.8, 17.2, 19.2, 6.8) <= hw_sq
}

struct SlotCacheEntry {
    found_composer: bool,
    no_room: bool,
    slot_x: f64,
    slot_y: f64,
    win_left: i32,
    win_top: i32,
    win_w: i32,
    win_h: i32,
    window_title: String,
    has_draft: bool,
    occluded: bool,
    miss_streak: u8,
    last_probed: Instant,
}

static SLOT_CACHE: OnceLock<Mutex<HashMap<isize, SlotCacheEntry>>> = OnceLock::new();

fn slot_map() -> &'static Mutex<HashMap<isize, SlotCacheEntry>> {
    SLOT_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_system_shell_proc(name: &str) -> bool {
    let ignored = [
        "sparkin",
        "promptcompanion",
        "explorer",
        "shellhost",
        "shellexperiencehost",
        "startmenuexperiencehost",
        "searchhost",
        "searchapp",
        "textinputhost",
        "taskmgr",
        "lockapp",
        "applicationframehost",
        "dwm",
        "sihost",
    ];
    let lower = name.to_lowercase();
    ignored.iter().any(|x| *x == lower)
}

pub fn get_active_foreground_app(store: &Arc<RuntimeStore>) -> (isize, String) {
    unsafe {
        let fg = GetForegroundWindow();
        let fg_val = fg.0 as isize;
        if fg_val != 0 {
            let proc_name = get_process_name_of_hwnd(fg);
            if !proc_name.is_empty() && !is_system_shell_proc(&proc_name) {
                if store.is_target_process(&proc_name) {
                    return (fg_val, proc_name);
                }
            }
        }
        // When taskbar/tray is clicked or no target app is currently foreground,
        // use the most recent active target app so the tray menu always matches IM vs AI/Coding!
        let recent = store.last_recent_app.read().unwrap().clone();
        let last_hwnd = *store.last_active_target_hwnd.read().unwrap();
        if !recent.is_empty() && store.is_target_process(&recent) {
            return (last_hwnd, recent);
        }
        let prev_target = target_proc_lock()
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        if !prev_target.is_empty() && store.is_target_process(&prev_target) {
            return (last_hwnd, prev_target);
        }
        (0, recent)
    }
}

fn get_process_name_of_hwnd(hwnd: HWND) -> String {
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(hproc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(hproc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(hproc);
        if !ok || len == 0 {
            return String::new();
        }
        let full = OsString::from_wide(&buf[..len as usize])
            .to_string_lossy()
            .to_string();
        Path::new(&full)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    }
}

fn get_window_title_of_hwnd(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..len as usize])
        }
    }
}

fn is_browser_process(proc_lower: &str) -> bool {
    matches!(
        proc_lower,
        "chrome" | "msedge" | "brave" | "arc" | "firefox" | "vivaldi" | "opera" | "chromium"
    )
}

pub fn poll_foreground_and_slot(
    store: &Arc<RuntimeStore>,
    console_hwnd: isize,
    tray_menu_hwnd: isize,
) -> Option<ForegroundPoll> {
    unsafe {
        let fg = GetForegroundWindow();
        let fg_val = fg.0 as isize;
        if fg_val == 0 {
            request_alt_e_hotkey(false);
            return Some(ForegroundPoll {
                is_target: false,
                target_hwnd: 0,
                proc_name: String::new(),
                icon_x: -2000,
                icon_y: -2000,
                has_draft: false,
            });
        }

        let inline_hwnd = INLINE_HWND.load(Ordering::Relaxed);
        if fg_val == inline_hwnd
            || (tray_menu_hwnd != 0 && fg_val == tray_menu_hwnd)
            || INLINE_DRAGGING.load(Ordering::Relaxed)
        {
            return None;
        }

        if console_hwnd != 0 && fg_val == console_hwnd {
            request_alt_e_hotkey(false);
            return Some(ForegroundPoll {
                is_target: false,
                target_hwnd: 0,
                proc_name: "SparkIn".into(),
                icon_x: -2000,
                icon_y: -2000,
                has_draft: false,
            });
        }

        let proc_name = get_process_name_of_hwnd(fg);
        if !proc_name.is_empty() && !is_system_shell_proc(&proc_name) {
            let mut changed = false;
            {
                let mut rec = store.last_recent_app.write().unwrap();
                if !rec.eq_ignore_ascii_case(&proc_name) {
                    *rec = proc_name.clone();
                    changed = true;
                }
            }
            if changed {
                store.app_db.bump_activity(&proc_name);
            }
        }

        if !store.is_target_process(&proc_name) {
            request_alt_e_hotkey(false);
            return Some(ForegroundPoll {
                is_target: false,
                target_hwnd: fg_val,
                proc_name,
                icon_x: -2000,
                icon_y: -2000,
                has_draft: false,
            });
        }

        // Avoid hijacking WeChat's native Alt+E emoji shortcut; Ctrl+Alt+E & inline click remain active
        let proc_lower = proc_name.to_lowercase();
        let skip_alt_e = proc_lower == "weixin" || proc_lower == "wechat";
        request_alt_e_hotkey(!skip_alt_e);
        *store.last_active_target_hwnd.write().unwrap() = fg_val;
        CURRENT_TARGET_HWND.store(fg_val, Ordering::SeqCst);
        if let Ok(mut tp) = target_proc_lock().lock() {
            if !tp.eq_ignore_ascii_case(&proc_name) {
                *tp = proc_name.clone();
            }
        }

        if IsIconic(fg).as_bool() || !IsWindowVisible(fg).as_bool() {
            return Some(ForegroundPoll {
                is_target: false,
                target_hwnd: fg_val,
                proc_name,
                icon_x: -2000,
                icon_y: -2000,
                has_draft: false,
            });
        }

        let mut wr = RECT::default();
        if GetWindowRect(fg, &mut wr).is_err()
            || (wr.right - wr.left) < 260
            || (wr.bottom - wr.top) < 180
        {
            // Small popup / menu / flyout window took foreground -> hide inline icon immediately!
            return Some(ForegroundPoll {
                is_target: false,
                target_hwnd: fg_val,
                proc_name,
                icon_x: -2000,
                icon_y: -2000,
                has_draft: false,
            });
        }

        let cur_w = wr.right - wr.left;
        let cur_h = wr.bottom - wr.top;
        let cur_title = get_window_title_of_hwnd(fg);
        let in_active_anim = VISUAL_STATE.load(Ordering::Relaxed) != 0;

        // Fast 55ms focus + session-switch probing:
        // Since we no longer scan unfocused DOM trees with FindAll, probing GetFocusedElement takes <0.2ms.
        // Whenever window size OR session/tab title changes, or every 55ms while idle, re-verify focus immediately
        // so page init, input blur, and session/tab switching hide the icon with zero lag or stale residue!
        let need_uia_probe = {
            if let Ok(map) = slot_map().lock() {
                match map.get(&fg_val) {
                    Some(sc) => {
                        let session_or_size_changed = sc.win_w != cur_w
                            || sc.win_h != cur_h
                            || sc.window_title != cur_title;
                        if session_or_size_changed {
                            true
                        } else if in_active_anim && sc.found_composer && !sc.no_room {
                            // Keep spinner / completion checkmark steady during active paste replacement
                            false
                        } else {
                            sc.last_probed.elapsed().as_millis() >= 55
                        }
                    }
                    None => true,
                }
            } else {
                true
            }
        };

        if need_uia_probe {
            probe_uia_slot_for_hwnd(fg_val, wr, &proc_lower, &cur_title);
        }

        let (_auto_snap, offset) = {
            let cfg = store.config.read().unwrap();
            let off = cfg
                .app_offsets
                .get(&proc_lower)
                .cloned()
                .unwrap_or_default();
            (cfg.auto_snap_uia, off)
        };

        // Strict Focus & Active-Session Gating:
        // Even if the user previously custom-dragged an offset for this app, NEVER display the icon unless
        // an active session's search/prompt input is currently focused (`sc.found_composer == true`)!
        let mut has_draft = true;
        let mut dom_occluded = false;
        let mut hide_for_layout = false;
        let (btn_x, btn_y) = if let Ok(map) = slot_map().lock() {
            if let Some(sc) = map.get(&fg_val) {
                has_draft = sc.has_draft;
                dom_occluded = sc.occluded;
                if !sc.found_composer || sc.no_room {
                    hide_for_layout = true;
                    (-2000, -2000)
                } else if offset.custom_dragged {
                    (
                        wr.right - (offset.right_offset as i32) - (BTN_SIZE_PX as i32),
                        wr.bottom - (offset.bottom_offset as i32) - (BTN_SIZE_PX as i32),
                    )
                } else {
                    let dx = wr.left - sc.win_left;
                    let dy = wr.top - sc.win_top;
                    ((sc.slot_x.round() as i32) + dx, (sc.slot_y.round() as i32) + dy)
                }
            } else {
                hide_for_layout = true;
                (-2000, -2000)
            }
        } else {
            hide_for_layout = true;
            (-2000, -2000)
        };

        let out_of_window = btn_x < wr.left + 8
            || btn_x + (BTN_SIZE_PX as i32) > wr.right - 4
            || btn_y < wr.top + 32
            || btn_y + (BTN_SIZE_PX as i32) > wr.bottom - 4;

        if hide_for_layout || out_of_window {
            return Some(ForegroundPoll {
                is_target: false,
                target_hwnd: fg_val,
                proc_name,
                icon_x: -2000,
                icon_y: -2000,
                has_draft,
            });
        }

        // Layer 1 (50ms fast Win32 check): ensure no other top-level HWND / popup window covers any alpha=0 corner of the slot
        let win_occluded = is_slot_covered_by_other_hwnd(fg_val, inline_hwnd, btn_x, btn_y);
        if dom_occluded || win_occluded {
            return Some(ForegroundPoll {
                is_target: false,
                target_hwnd: fg_val,
                proc_name,
                icon_x: -2000,
                icon_y: -2000,
                has_draft,
            });
        }

        // Keep non-topmost inline icon synced 1 layer above target_hwnd whenever user clicks inside target_hwnd
        if inline_hwnd != 0 {
            let prev = GetWindow(fg, GW_HWNDPREV).unwrap_or_default();
            if prev.0 as isize != inline_hwnd {
                let _ = PostMessageW(
                    HWND(inline_hwnd as *mut _),
                    WM_APP_ZORDER,
                    WPARAM(fg_val as usize),
                    LPARAM(0),
                );
            }
        }

        // Outer window is 36x36 with 4px margin around the 28x28 vector toolbar slot
        Some(ForegroundPoll {
            is_target: true,
            target_hwnd: fg_val,
            proc_name,
            icon_x: btn_x - 4,
            icon_y: btn_y - 4,
            has_draft,
        })
    }
}

const SLOT_PROBE_OFFSETS: [(i32, i32); 8] = [
    (1, 1),
    (14, 0),
    (27, 1),
    (0, 14),
    (28, 14),
    (1, 27),
    (14, 28),
    (27, 27),
];

unsafe fn is_slot_covered_by_other_hwnd(
    target_hwnd: isize,
    inline_hwnd: isize,
    btn_x: i32,
    btn_y: i32,
) -> bool {
    // Use per-pixel alpha-aware WindowFromPoint on the 8 alpha=0 perimeter points:
    // - Sees straight through invisible full-screen WS_EX_LAYERED standby windows (e.g. PixPin / Snipaste)!
    // - Catches every real opaque window / popup / menu covering the slot!
    for (ox, oy) in SLOT_PROBE_OFFSETS {
        let pt = POINT {
            x: btn_x + ox,
            y: btn_y + oy,
        };
        let hit_w = WindowFromPoint(pt);
        if hit_w.0.is_null() {
            continue;
        }
        let root = GetAncestor(hit_w, GA_ROOT);
        let r_val = if root.0.is_null() {
            hit_w.0 as isize
        } else {
            root.0 as isize
        };
        if r_val != 0 && r_val != target_hwnd && r_val != inline_hwnd {
            return true;
        }
    }
    false
}

thread_local! {
    static TL_UIA: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) };
}

fn with_uia<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&IUIAutomation) -> Option<R>,
{
    TL_UIA.with(|cell| {
        let uia_opt = {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    if let Ok(inst) =
                        CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                    {
                        *slot = Some(inst);
                    }
                }
            }
            slot.clone()
        };
        let uia = uia_opt.as_ref()?;
        f(uia)
    })
}

unsafe fn element_belongs_to_hwnd(
    walker: &IUIAutomationTreeWalker,
    el: &IUIAutomationElement,
    target_hwnd: isize,
) -> bool {
    // Fast process-ID precheck first
    let mut target_pid: u32 = 0;
    GetWindowThreadProcessId(HWND(target_hwnd as *mut _), Some(&mut target_pid));
    let el_pid = el.CurrentProcessId().unwrap_or(0) as u32;
    if target_pid != 0 && el_pid != 0 && el_pid != target_pid {
        return false;
    }

    // Walk up to 48 UIA hops (Qt6 WeChat 4.0 Edit is at 18 hops; Electron/React Feishu/Notion/Slack can be 20-35 hops!)
    let mut cur = el.clone();
    for _ in 0..48 {
        if let Ok(nh) = cur.CurrentNativeWindowHandle() {
            if !nh.0.is_null() {
                let raw = nh.0 as isize;
                if raw == target_hwnd {
                    return true;
                }
                let root = GetAncestor(nh, GA_ROOT);
                return !root.0.is_null() && (root.0 as isize) == target_hwnd;
            }
        }
        let Ok(parent) = walker.GetParentElement(&cur) else {
            break;
        };
        cur = parent;
    }
    target_pid != 0 && el_pid == target_pid
}

fn is_browser_chrome_views_class(cls_lower: &str) -> bool {
    cls_lower.contains("omnibox")
        || cls_lower.contains("locationbar")
        || cls_lower.contains("toolbar")
        || cls_lower.contains("topcontainer")
        || cls_lower.contains("findbar")
        || cls_lower.contains("bubble")
        || cls_lower.contains("flyout")
        || cls_lower.contains("autofill")
        || cls_lower.contains("menuscroll")
        || cls_lower.ends_with("views")
}

/// For browsers (Edge / Chrome / Brave / Arc / Firefox), verifies that `el` genuinely lives inside
/// a rendered Web Page `Document` (NOT the browser's own Address Bar / Omnibox, Find bar, or Toolbar flyout)
/// and returns that `Document` element for strict browser-UI occlusion checks.
unsafe fn resolve_browser_web_document(
    walker: &IUIAutomationTreeWalker,
    el: &IUIAutomationElement,
    target_hwnd: isize,
) -> Option<IUIAutomationElement> {
    let mut cur = el.clone();
    let mut found_doc: Option<IUIAutomationElement> = None;

    for _ in 0..36 {
        if let Ok(cls) = cur.CurrentClassName() {
            let cl = cls.to_string().to_lowercase();
            if !cl.is_empty() && is_browser_chrome_views_class(&cl) {
                return None;
            }
        }
        if let Ok(ct) = cur.CurrentControlType() {
            if ct == UIA_ToolBarControlTypeId || ct == UIA_MenuControlTypeId || ct == UIA_MenuBarControlTypeId {
                return None;
            }
            if ct == UIA_DocumentControlTypeId && found_doc.is_none() {
                found_doc = Some(cur.clone());
            }
        }
        if let Ok(nh) = cur.CurrentNativeWindowHandle() {
            if !nh.0.is_null() {
                let raw = nh.0 as isize;
                let root = GetAncestor(nh, GA_ROOT);
                let root_val = if root.0.is_null() { raw } else { root.0 as isize };
                if root_val == target_hwnd {
                    break;
                }
            }
        }
        let Ok(parent) = walker.GetParentElement(&cur) else {
            break;
        };
        cur = parent;
    }

    found_doc
}

unsafe fn is_focused_search_or_composer_input(
    walker: &IUIAutomationTreeWalker,
    el: &IUIAutomationElement,
    target_hwnd: isize,
    wr: RECT,
    proc_lower: &str,
    window_title: &str,
) -> Option<(RECT, Option<IUIAutomationElement>)> {
    if !el.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true) {
        return None;
    }
    let ct = el.CurrentControlType().ok()?;
    let r = el.CurrentBoundingRectangle().ok()?;
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let win_w = wr.right - wr.left;
    let win_h = wr.bottom - wr.top;
    let is_browser = is_browser_process(proc_lower);
    let is_antigravity = proc_lower.starts_with("antigravity");

    let min_w = if is_browser { 260 } else { 200 };
    let min_h = if is_browser { 26 } else { 16 };
    let max_h = 460.min((win_h as f64 * 0.56) as i32);
    if w < min_w || h < min_h || h > max_h {
        return None;
    }

    let min_top = if is_browser { wr.top + 82 } else { wr.top + 42 };
    if r.left < wr.left - 12
        || r.right > wr.right + 12
        || r.top < min_top
        || r.bottom > wr.bottom + 12
    {
        return None;
    }

    // Structural Browser Isolation (Edge / Chrome / etc.):
    // Require the input to live inside a rendered Web Page `Document`, 100% excluding Browser Address Bar (Omnibox),
    // Address Bar Suggestions, Ctrl+F Find Bar, Favorites/Downloads Toolbar inputs regardless of toolbar height!
    let web_doc_opt = if is_browser {
        let doc = resolve_browser_web_document(walker, el, target_hwnd)?;
        if let Ok(dr) = doc.CurrentBoundingRectangle() {
            // Ensure input sits inside the visible web document viewport (not scrolled under browser top chrome!)
            if r.top < dr.top || r.bottom > dr.bottom + 8 {
                return None;
            }
        }
        Some(doc)
    } else {
        None
    };

    if is_antigravity {
        let title_trimmed = window_title.trim();
        if title_trimmed.is_empty() {
            return None;
        }
        // Only exclude narrow top-left sidebar search boxes; allow the composer even when the sidebar is collapsed!
        if win_w >= 680 && r.left < wr.left + 200 && r.top < wr.top + 180 && w < 260 {
            return None;
        }
    }

    let mut has_writable_vp = false;
    if let Ok(vp) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
        if vp.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(false) {
            return None;
        }
        has_writable_vp = true;
    }

    let has_text_pattern = el.GetCurrentPattern(UIA_TextPatternId).is_ok();

    if ct == UIA_EditControlTypeId {
        if has_text_pattern || has_writable_vp {
            return Some((r, web_doc_opt));
        }
        return None;
    }

    if ct == UIA_ComboBoxControlTypeId {
        if has_text_pattern {
            return Some((r, web_doc_opt));
        }
        return None;
    }

    if (ct == UIA_DocumentControlTypeId
        || ct == UIA_CustomControlTypeId
        || ct == UIA_GroupControlTypeId)
        && h <= 360
        && !(is_browser && ct == UIA_DocumentControlTypeId && w > (win_w - 48) && h > 220)
        && (has_text_pattern || has_writable_vp)
    {
        return Some((r, web_doc_opt));
    }

    None
}

/// Strictly resolves ONLY an actively focused search/composer input inside `target_hwnd`.
unsafe fn resolve_focused_composer(
    uia: &IUIAutomation,
    target_hwnd: isize,
    wr: RECT,
    proc_lower: &str,
    window_title: &str,
) -> Option<(IUIAutomationElement, RECT, Option<IUIAutomationElement>)> {
    let focused = uia.GetFocusedElement().ok()?;
    if !focused
        .CurrentHasKeyboardFocus()
        .map(|b| b.as_bool())
        .unwrap_or(false)
    {
        return None;
    }

    let walker = uia.ControlViewWalker().ok()?;
    if !element_belongs_to_hwnd(&walker, &focused, target_hwnd) {
        return None;
    }

    if let Some((ir, doc_opt)) =
        is_focused_search_or_composer_input(&walker, &focused, target_hwnd, wr, proc_lower, window_title)
    {
        return Some((focused, ir, doc_opt));
    }

    let mut cur = focused;
    for _ in 0..6 {
        let Ok(parent) = walker.GetParentElement(&cur) else {
            break;
        };
        if let Ok(ct) = parent.CurrentControlType() {
            if ct == UIA_WindowControlTypeId || ct == UIA_DocumentControlTypeId {
                break;
            }
        }
        if let Some((ir, doc_opt)) =
            is_focused_search_or_composer_input(&walker, &parent, target_hwnd, wr, proc_lower, window_title)
        {
            return Some((parent, ir, doc_opt));
        }
        cur = parent;
    }
    None
}

unsafe fn is_composer_input(el: &IUIAutomationElement, wr: RECT, is_focused: bool) -> Option<RECT> {
    let ct = el.CurrentControlType().ok()?;
    let r = el.CurrentBoundingRectangle().ok()?;
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let win_h = wr.bottom - wr.top;

    let min_w = if is_focused { 180 } else { 200 };
    let min_h = 16;
    if w < min_w || h < min_h || h > 460.min((win_h as f64 * 0.56) as i32) {
        return None;
    }
    if r.left < wr.left - 16
        || r.right > wr.right + 16
        || r.top < wr.top + 42
        || r.bottom > wr.bottom + 16
    {
        return None;
    }
    if r.top < wr.top + 94 && h <= 42 {
        return None;
    }

    let mut has_writable_vp = false;
    if let Ok(vp) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
        if vp.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(false) {
            return None;
        }
        has_writable_vp = true;
    }
    let has_text = el.GetCurrentPattern(UIA_TextPatternId).is_ok();

    if ct == UIA_EditControlTypeId && (has_text || has_writable_vp) {
        return Some(r);
    }
    if ct == UIA_ComboBoxControlTypeId && has_text {
        return Some(r);
    }
    None
}

/// Reads the typed draft length across both ValuePattern (standard Edit/ComboBox) and
/// TextPattern (rich-text contenteditable like Feishu Slate / Antigravity / Notion / Slack).
unsafe fn input_has_meaningful_draft(el: &IUIAutomationElement) -> bool {
    let count_visible = |raw: &str| -> usize {
        raw.chars()
            .filter(|c| !c.is_whitespace() && *c != '\u{200B}' && *c != '\u{FEFF}' && *c != '\u{200C}' && *c != '\u{200D}')
            .count()
    };

    if let Ok(vp) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
        if let Ok(val) = vp.CurrentValue() {
            return count_visible(&val.to_string()) >= 2;
        }
    }
    if let Ok(tp) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
        if let Ok(range) = tp.DocumentRange() {
            if let Ok(txt) = range.GetText(64) {
                return count_visible(&txt.to_string()) >= 2;
            }
        }
    }
    // If an app exposes neither ValuePattern nor TextPattern text reading, allow icon to stay usable
    true
}

/// Returns true when `resolve_focused_composer` missed due to a likely transient UIA/DOM hiccup
/// (COM error, momentary HasKeyboardFocus=false, or bare Document/Group container during Electron re-render)
/// rather than the user intentionally focusing a different window or interactive control.
unsafe fn is_transient_uia_focus_glitch(uia: &IUIAutomation, target_hwnd: isize) -> bool {
    let Ok(focused) = uia.GetFocusedElement() else {
        return true;
    };
    if !focused
        .CurrentHasKeyboardFocus()
        .map(|b| b.as_bool())
        .unwrap_or(false)
    {
        return true;
    }
    let Ok(walker) = uia.ControlViewWalker() else {
        return true;
    };
    if !element_belongs_to_hwnd(&walker, &focused, target_hwnd) {
        return false;
    }
    match focused.CurrentControlType() {
        Ok(ct) => {
            ct == UIA_DocumentControlTypeId
                || ct == UIA_GroupControlTypeId
                || ct == UIA_CustomControlTypeId
        }
        Err(_) => true,
    }
}

/// Finds the best horizontal gap on a toolbar row (preferring the rightmost gap wide enough
/// to sit cleanly to the left of the right-side action cluster, without relying on a brittle 50% midpoint).
fn find_best_band_slot(
    widgets: &[(f64, f64, f64, bool)],
    band_left: f64,
    band_right: f64,
) -> Option<(f64, f64)> {
    if widgets.is_empty() {
        return None;
    }
    let mut sorted: Vec<(f64, f64, f64, bool)> = widgets.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Merge overlapping or tightly touching controls (<= 8px apart) into contiguous clusters
    // so e.g. Antigravity's left cluster [+, Model, Permission, Context%] stays one cluster
    // and never gets falsely split at 50%.
    let mut clusters: Vec<(f64, f64, f64, bool)> = Vec::new();
    for (l, r, cy, is_btn) in sorted {
        if let Some(last) = clusters.last_mut() {
            if l <= last.1 + 8.0 {
                if r > last.1 {
                    last.1 = r;
                }
                if is_btn && !last.3 {
                    last.2 = cy;
                    last.3 = true;
                }
                continue;
            }
        }
        clusters.push((l, r, cy, is_btn));
    }

    let min_gap = BTN_SIZE_PX + 6.0;
    let ideal_gap = BTN_SIZE_PX + 10.0;

    // 1. Prefer the rightmost inter-cluster gap that fits BTN_SIZE_PX + margin
    for pair in clusters.windows(2).rev() {
        let gap_l = pair[0].1;
        let gap_r = pair[1].0;
        let gap_w = gap_r - gap_l;
        if gap_w >= min_gap {
            let sx = if gap_w >= ideal_gap {
                gap_r - BTN_SIZE_PX - 6.0
            } else {
                gap_l + (gap_w - BTN_SIZE_PX) * 0.5
            };
            let cy = pair[1].2;
            return Some((sx, cy - BTN_SIZE_PX * 0.5));
        }
    }

    // 2. If all controls sit on the right half, place immediately to the left of the first control
    let first = clusters[0];
    if first.0 - band_left >= min_gap {
        return Some((first.0 - BTN_SIZE_PX - 6.0, first.2 - BTN_SIZE_PX * 0.5));
    }

    // 3. If all controls sit on the left half, place near the right edge of the band
    let last = clusters[clusters.len() - 1];
    if band_right - last.1 >= min_gap {
        return Some((band_right - BTN_SIZE_PX - 6.0, last.2 - BTN_SIZE_PX * 0.5));
    }

    None
}

fn probe_uia_slot_for_hwnd(
    target_hwnd: isize,
    wr: RECT,
    proc_lower: &str,
    window_title: &str,
) {
    let mut next_entry = SlotCacheEntry {
        found_composer: false,
        no_room: false,
        slot_x: -2000.0,
        slot_y: -2000.0,
        win_left: wr.left,
        win_top: wr.top,
        win_w: wr.right - wr.left,
        win_h: wr.bottom - wr.top,
        window_title: window_title.to_string(),
        has_draft: false,
        occluded: false,
        miss_streak: 0,
        last_probed: Instant::now(),
    };

    let mut transient_miss = false;

    let probed = with_uia(|uia| unsafe {
        let Some((input_el, ir, web_doc_opt)) =
            resolve_focused_composer(uia, target_hwnd, wr, proc_lower, window_title)
        else {
            transient_miss = is_transient_uia_focus_glitch(uia, target_hwnd);
            return Some(());
        };

        let ir_w = ir.right - ir.left;
        let ir_h = ir.bottom - ir.top;
        let win_h = wr.bottom - wr.top;

        // Spatial-Envelope Card Climbing (1..=3 hops):
        // Places SparkIn cleanly on the app's action toolbar row (outside the text editing area)
        // so it never crowds typed text in Antigravity, WeChat, Feishu, Chrome, or Edge!
        let mut tight_card: Option<(IUIAutomationElement, RECT)> = None;
        let mut parent1_opt: Option<IUIAutomationElement> = None;
        let mut parent2_opt: Option<IUIAutomationElement> = None;

        if let Ok(walker) = uia.ControlViewWalker() {
            let max_card_h = (ir_h + 130).min(260.max((win_h as f64 * 0.45) as i32));
            let mut cur = input_el.clone();
            for depth in 1..=3 {
                let Ok(anc) = walker.GetParentElement(&cur) else {
                    break;
                };
                if depth == 1 {
                    parent1_opt = Some(anc.clone());
                } else if depth == 2 {
                    parent2_opt = Some(anc.clone());
                }
                if let Ok(pr) = anc.CurrentBoundingRectangle() {
                    let pw = pr.right - pr.left;
                    let ph = pr.bottom - pr.top;
                    let fits_envelope = pw >= ir_w - 8
                        && pw <= ir_w + 340
                        && ph >= ir_h - 4
                        && ph <= max_card_h
                        && pr.left >= ir.left - 120
                        && pr.right <= ir.right + 240
                        && pr.top >= ir.top - 56
                        && pr.bottom <= ir.bottom + 84;
                    if fits_envelope {
                        tight_card = Some((anc.clone(), pr));
                        cur = anc;
                        continue;
                    }
                }
                break;
            }
        }

        let is_in_dropdown_list = |walker: &IUIAutomationTreeWalker, el: &IUIAutomationElement| -> bool {
            let mut c = el.clone();
            for _ in 0..3 {
                let Ok(p) = walker.GetParentElement(&c) else {
                    break;
                };
                if let Ok(pct) = p.CurrentControlType() {
                    if pct == UIA_ListControlTypeId
                        || pct == UIA_ListItemControlTypeId
                        || pct == UIA_MenuControlTypeId
                        || pct == UIA_MenuItemControlTypeId
                    {
                        return true;
                    }
                }
                c = p;
            }
            false
        };

        let mut widgets: Vec<(i32, RECT)> = Vec::new();
        let walker_opt = uia.ControlViewWalker().ok();
        let (env_left, env_right) = if let Some((ref card_el, card_r)) = tight_card {
            if let Ok(c_btn) = uia.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &windows::core::VARIANT::from(UIA_ButtonControlTypeId.0),
            ) {
                if let Ok(c_img) = uia.CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &windows::core::VARIANT::from(UIA_ImageControlTypeId.0),
                ) {
                    if let Ok(cond) = uia.CreateOrCondition(&c_btn, &c_img) {
                        if let Ok(list) = card_el.FindAll(TreeScope_Descendants, &cond) {
                            let n = list.Length().unwrap_or(0).min(64);
                            for idx in 0..n {
                                if let Ok(el) = list.GetElement(idx) {
                                    let same = uia
                                        .CompareElements(&el, &input_el)
                                        .map(|b| b.as_bool())
                                        .unwrap_or(false);
                                    let in_drop = walker_opt
                                        .as_ref()
                                        .map(|w| is_in_dropdown_list(w, &el))
                                        .unwrap_or(false);
                                    if !same && !in_drop {
                                        if let (Ok(ct), Ok(br)) =
                                            (el.CurrentControlType(), el.CurrentBoundingRectangle())
                                        {
                                            widgets.push((ct.0, br));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            (card_r.left.min(ir.left), card_r.right.max(ir.right))
        } else {
            if let (Some(ref walker), Some(p1)) = (&walker_opt, parent1_opt.as_ref()) {
                let mut child_opt = walker.GetFirstChildElement(p1).ok();
                let mut guard = 0;
                while let Some(child) = child_opt {
                    guard += 1;
                    if guard > 48 {
                        break;
                    }
                    let same = uia
                        .CompareElements(&child, &input_el)
                        .map(|b| b.as_bool())
                        .unwrap_or(false);
                    if !same {
                        if let (Ok(ct), Ok(br)) =
                            (child.CurrentControlType(), child.CurrentBoundingRectangle())
                        {
                            let is_widget = ct == UIA_ButtonControlTypeId
                                || ct == UIA_ImageControlTypeId
                                || ct == UIA_CustomControlTypeId
                                || ct == UIA_GroupControlTypeId;
                            if is_widget
                                && !is_in_dropdown_list(walker, &child)
                                && br.left >= ir.left - 56
                                && br.right <= ir.right + 220
                                && br.top >= ir.top - 12
                                && br.bottom <= ir.bottom + 58
                            {
                                widgets.push((ct.0, br));
                            }
                        }
                    }
                    child_opt = walker.GetNextSiblingElement(&child).ok();
                }
            }
            (ir.left, ir.right)
        };

        let mut inline_widgets: Vec<(f64, f64, f64, bool)> = Vec::new();
        let mut bottom_widgets: Vec<(f64, f64, f64, bool)> = Vec::new();

        for (ct_id, br) in widgets {
            let bw = br.right - br.left;
            let bh = br.bottom - br.top;
            if bw < 12 || bw > 220 || bh < 12 || bh > 48 {
                continue;
            }
            if br.left <= ir.left + 4 && br.right >= ir.right - 4 && bh >= ir_h - 4 {
                continue;
            }

            let on_inline_pill = ir_h <= 72
                && br.top >= ir.top - 10
                && br.bottom <= ir.bottom + 10
                && br.left >= env_left - 24
                && br.right <= env_right + 160;
            let on_bottom_band = !on_inline_pill
                && br.top >= ir.bottom - 14
                && br.top <= ir.bottom + 54
                && br.left >= env_left - 24
                && br.right <= env_right + 48;

            if !on_inline_pill && !on_bottom_band {
                continue;
            }

            let cy = (br.top as f64) + (bh as f64) * 0.5;
            let is_btn = ct_id == UIA_ButtonControlTypeId.0;

            if on_inline_pill {
                inline_widgets.push((br.left as f64, br.right as f64, cy, is_btn));
            } else if on_bottom_band {
                bottom_widgets.push((br.left as f64, br.right as f64, cy, is_btn));
            }
        }

        let inline_band_slot =
            find_best_band_slot(&inline_widgets, env_left as f64, (env_right + 160) as f64);
        let bottom_band_slot =
            find_best_band_slot(&bottom_widgets, env_left as f64, (env_right + 48) as f64);

        // Prefer inline pill slot -> bottom toolbar gap slot -> clean fallback inside the right edge
        // of the input box itself (so packed toolbars in narrow/split Antigravity panes never hide the icon!).
        let (slot_x, slot_y) = if let Some(pos) = inline_band_slot {
            pos
        } else if let Some(pos) = bottom_band_slot {
            pos
        } else {
            let sy = if ir_h <= 56 {
                (ir.top as f64) + ((ir_h as f64) - BTN_SIZE_PX) * 0.5
            } else {
                (ir.bottom as f64) - BTN_SIZE_PX - 6.0
            };
            ((ir.right as f64) - BTN_SIZE_PX - 6.0, sy)
        };

        let no_room = ir_w < 145 || (slot_x as i32) < env_left - 6;

        let has_draft = input_has_meaningful_draft(&input_el);

        let mut occluded = false;
        if !no_room {
            if let Ok(walker) = uia.ControlViewWalker() {
                let card_el_opt = tight_card.as_ref().map(|(c, _)| c);
                let sx = slot_x.round() as i32;
                let sy = slot_y.round() as i32;
                let uia_corners = [(2, 2), (26, 2), (2, 26), (26, 26)];
                for (ox, oy) in uia_corners {
                    let pt = POINT {
                        x: sx + ox,
                        y: sy + oy,
                    };
                    if is_uia_point_occluded_by_overlay(
                        uia,
                        &walker,
                        target_hwnd,
                        &input_el,
                        ir,
                        parent1_opt.as_ref(),
                        parent2_opt.as_ref(),
                        card_el_opt,
                        web_doc_opt.as_ref(),
                        pt,
                    ) {
                        occluded = true;
                        break;
                    }
                }
            }
        }

        next_entry.found_composer = true;
        next_entry.no_room = no_room;
        next_entry.slot_x = slot_x;
        next_entry.slot_y = slot_y;
        next_entry.has_draft = has_draft;
        next_entry.occluded = occluded;
        next_entry.miss_streak = 0;
        Some(())
    });

    if probed.is_none() {
        transient_miss = true;
    }

    if let Ok(mut map) = slot_map().lock() {
        if !next_entry.found_composer && transient_miss {
            if let Some(prev) = map.get_mut(&target_hwnd) {
                let same_frame = prev.found_composer
                    && !prev.no_room
                    && !prev.occluded
                    && prev.win_w == next_entry.win_w
                    && prev.win_h == next_entry.win_h
                    && prev.window_title == next_entry.window_title;
                if same_frame && prev.miss_streak < 3 {
                    prev.miss_streak += 1;
                    prev.last_probed = Instant::now();
                    return;
                }
            }
        }
        map.insert(target_hwnd, next_entry);
    }
}

unsafe fn is_uia_point_occluded_by_overlay(
    uia: &IUIAutomation,
    walker: &IUIAutomationTreeWalker,
    target_hwnd: isize,
    input_el: &IUIAutomationElement,
    ir: RECT,
    parent_opt: Option<&IUIAutomationElement>,
    grand_opt: Option<&IUIAutomationElement>,
    card_opt: Option<&IUIAutomationElement>,
    web_doc_opt: Option<&IUIAutomationElement>,
    pt: POINT,
) -> bool {
    let Ok(hit) = uia.ElementFromPoint(pt) else {
        return false;
    };

    let inline_hwnd = INLINE_HWND.load(Ordering::Relaxed);
    if let Ok(nh) = hit.CurrentNativeWindowHandle() {
        let h_val = nh.0 as isize;
        if h_val != 0 && h_val == inline_hwnd {
            return false;
        }
    }

    // If ElementFromPoint hits the bare Document background directly, OR an ancestor Group that
    // encloses the composer input box (empty whitespace on Antigravity's composer/toolbar row),
    // it is uncovered background — NOT an in-page popover/modal!
    if let Ok(hit_ct) = hit.CurrentControlType() {
        if hit_ct == UIA_DocumentControlTypeId {
            return false;
        }
        if hit_ct == UIA_GroupControlTypeId && web_doc_opt.is_none() {
            if let Ok(hr) = hit.CurrentBoundingRectangle() {
                if hr.left <= ir.left + 4
                    && hr.right >= ir.right - 4
                    && hr.top <= ir.top + 4
                    && hr.bottom >= ir.bottom - 4
                {
                    return false;
                }
            }
        }
    }

    // In browsers, if ElementFromPoint hits browser native UI (e.g. Edge/Chrome Address Bar Suggestions,
    // Favorites/Downloads flyout, Autofill popup, Find bar) rather than a descendant of `web_doc_opt`,
    // it will NEVER reach `input_el` / `composer_host` / `web_doc_opt` -> immediately flagged as occluded!
    let mut cur = hit;
    let mut prev_child: Option<IUIAutomationElement> = None;

    for _ in 0..10 {
        if uia.CompareElements(&cur, input_el).map(|b| b.as_bool()).unwrap_or(false) {
            return false;
        }

        if let Ok(cls) = cur.CurrentClassName() {
            let cl = cls.to_string().to_lowercase();
            if !cl.is_empty() && is_browser_chrome_views_class(&cl) {
                return true;
            }
        }

        if let Ok(ct) = cur.CurrentControlType() {
            if ct == UIA_MenuControlTypeId
                || ct == UIA_MenuBarControlTypeId
                || ct == UIA_MenuItemControlTypeId
                || ct == UIA_ToolTipControlTypeId
                || ct == UIA_ListControlTypeId
                || ct == UIA_ListItemControlTypeId
            {
                return true;
            }
            if ct == UIA_WindowControlTypeId {
                let nh = cur.CurrentNativeWindowHandle().map(|h| h.0 as isize).unwrap_or(0);
                if nh != target_hwnd {
                    return true;
                }
            }
        }

        let matched_composer_host = parent_opt
            .map(|p| uia.CompareElements(&cur, p).map(|b| b.as_bool()).unwrap_or(false))
            .unwrap_or(false)
            || grand_opt
                .map(|gp| uia.CompareElements(&cur, gp).map(|b| b.as_bool()).unwrap_or(false))
                .unwrap_or(false)
            || card_opt
                .map(|cp| uia.CompareElements(&cur, cp).map(|b| b.as_bool()).unwrap_or(false))
                .unwrap_or(false);

        if matched_composer_host {
            if let Some(ch) = prev_child {
                if let Ok(cr) = ch.CurrentBoundingRectangle() {
                    let ch_h = cr.bottom - cr.top;
                    if ch_h > 76 && (cr.top < ir.top - 16 || cr.bottom > ir.bottom + 72) {
                        return true;
                    }
                }
            }
            return false;
        }

        // In browsers, reaching web_doc_opt cleanly means we are inside the same web page (not a browser native Views overlay!)
        if let Some(doc_el) = web_doc_opt {
            if uia.CompareElements(&cur, doc_el).map(|b| b.as_bool()).unwrap_or(false) {
                return false;
            }
        } else if let Ok(ct) = cur.CurrentControlType() {
            // In Electron / desktop apps (e.g. Antigravity), reaching Document cleanly without
            // passing through any Menu/List/ToolTip/foreign Window means we are on the app's own surface.
            if ct == UIA_DocumentControlTypeId {
                return false;
            }
        }

        let next_parent = walker.GetParentElement(&cur).ok();
        prev_child = Some(cur);
        match next_parent {
            Some(p) => cur = p,
            None => break,
        }
    }

    web_doc_opt.is_some() || parent_opt.is_some()
}

fn find_and_focus_composer_uia(target_hwnd: isize) -> (Option<String>, bool) {
    with_uia(|uia| unsafe {
        let raw_hwnd = HWND(target_hwnd as *mut _);
        let mut wr = RECT::default();
        GetWindowRect(raw_hwnd, &mut wr).ok()?;
        let win_h = wr.bottom - wr.top;
        let proc_lower = get_process_name_of_hwnd(raw_hwnd).to_lowercase();
        let title = get_window_title_of_hwnd(raw_hwnd);

        if let Some((el, _ir, _doc)) =
            resolve_focused_composer(uia, target_hwnd, wr, &proc_lower, &title)
        {
            let val = el
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()
                .and_then(|vp| vp.CurrentValue().ok())
                .map(|b: BSTR| b.to_string());
            return Some((val, true));
        }

        if let Ok(root) = uia.ElementFromHandle(HWND(target_hwnd as *mut _)) {
            let c_edit = uia
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &windows::core::VARIANT::from(UIA_EditControlTypeId.0),
                )
                .ok()?;
            let c_combo = uia
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &windows::core::VARIANT::from(UIA_ComboBoxControlTypeId.0),
                )
                .ok()?;
            let or_cond = uia.CreateOrCondition(&c_edit, &c_combo).ok()?;
            if let Ok(list) = root.FindAll(TreeScope_Descendants, &or_cond) {
                let count = list.Length().unwrap_or(0);
                let mut best: Option<IUIAutomationElement> = None;
                let mut best_score = -1i64;
                for i in 0..count {
                    if let Ok(item) = list.GetElement(i) {
                        if let Some(ir) = is_composer_input(&item, wr, false) {
                            let score = (ir.bottom as i64) * 2 + ((ir.right - ir.left) as i64);
                            if score > best_score {
                                best_score = score;
                                best = Some(item);
                            }
                        }
                    }
                }
                if let Some(el) = best {
                    let _ = el.SetFocus();
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    let val = el
                        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .ok()
                        .and_then(|vp| vp.CurrentValue().ok())
                        .map(|b: BSTR| b.to_string());
                    return Some((val, true));
                }
            }
        }

        // Guard against accidentally selecting the full read-only chat transcript Document (>56% window height)
        if let Ok(focused) = uia.GetFocusedElement() {
            if let (Ok(ct), Ok(r)) = (
                focused.CurrentControlType(),
                focused.CurrentBoundingRectangle(),
            ) {
                if ct == UIA_DocumentControlTypeId
                    && (r.bottom - r.top) > 480.min((win_h as f64 * 0.56) as i32)
                {
                    return Some((None, false));
                }
            }
        }

        Some((None, true))
    })
    .unwrap_or((None, true))
}

pub fn read_current_input_fast(target_hwnd: isize) -> Option<String> {
    let (val, _) = find_and_focus_composer_uia(target_hwnd);
    val
}

fn sanitize_im_recipient_hint(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return String::new();
    }
    for prefix in &[
        "发送给 ",
        "发送至 ",
        "发给 ",
        "与 ",
        "在 ",
        "Message ",
        "Send a message to ",
        "Chat with ",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
        }
    }
    for suffix in &[
        " 中发送消息",
        " 的对话",
        " - 企业微信",
        " - 飞书",
        " - Lark",
        " - 钉钉",
        " - 微信",
        " - WeChat",
        " - Slack",
    ] {
        if let Some(rest) = s.strip_suffix(suffix) {
            s = rest.trim().to_string();
        }
    }
    let generic = [
        "微信",
        "wechat",
        "weixin",
        "企业微信",
        "wxwork",
        "飞书",
        "lark",
        "钉钉",
        "dingtalk",
        "slack",
        "qq",
        "telegram",
        "输入",
        "请输入",
        "请输入消息",
        "消息",
        "消息输入框",
        "发送消息",
        "搜索",
        "input",
        "message",
        "chat",
    ];
    let lower = s.to_lowercase();
    if generic.iter().any(|g| lower == *g) {
        return String::new();
    }
    s.chars().take(64).collect()
}

pub fn inspect_target_scene(target_hwnd: isize) -> TargetSceneInfo {
    if target_hwnd == 0 {
        return TargetSceneInfo::default();
    }
    let raw_hwnd = HWND(target_hwnd as *mut _);
    let proc_name = get_process_name_of_hwnd(raw_hwnd);
    let is_im = is_im_process_name(&proc_name);
    if !is_im {
        return TargetSceneInfo {
            app_name: proc_name,
            is_im: false,
            recipient_hint: String::new(),
        };
    }

    let title = get_window_title_of_hwnd(raw_hwnd);
    let proc_lower = proc_name.to_lowercase();

    // Extract active chat recipient/group name directly from the focused IM input box (e.g. "李明  产品部" / "项目协作群")
    let uia_hint = with_uia(|uia| unsafe {
        let mut wr = RECT::default();
        GetWindowRect(raw_hwnd, &mut wr).ok()?;
        if let Some((el, _, _)) =
            resolve_focused_composer(uia, target_hwnd, wr, &proc_lower, &title)
        {
            if let Ok(nm) = el.CurrentName() {
                let cleaned = sanitize_im_recipient_hint(&nm.to_string());
                if !cleaned.is_empty() {
                    return Some(cleaned);
                }
            }
        }
        None
    })
    .unwrap_or_default();

    let recipient_hint = if !uia_hint.is_empty() {
        uia_hint
    } else {
        sanitize_im_recipient_hint(&title)
    };

    TargetSceneInfo {
        app_name: proc_name,
        is_im: true,
        recipient_hint,
    }
}

pub fn capture_draft_from_target(target_hwnd: isize) -> Result<String, String> {
    if target_hwnd == 0 {
        return Err("未找到目标窗口".into());
    }
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0 as isize != target_hwnd {
            let _ = SetForegroundWindow(HWND(target_hwnd as *mut _));
            std::thread::sleep(std::time::Duration::from_millis(65));
        }
    }

    let (direct_val, safe_focus) = find_and_focus_composer_uia(target_hwnd);
    if !safe_focus {
        return Err("请先点击输入框".into());
    }
    if let Some(v) = direct_val {
        if !v.trim().is_empty() {
            return Ok(v);
        }
    }

    let saved_clip = get_clipboard_unicode();
    let sentinel = "__SI_CAP_EMPTY__";
    set_clipboard_unicode(sentinel);

    wait_modifiers_release();
    send_ctrl_combo(VK_A);
    std::thread::sleep(std::time::Duration::from_millis(42));
    send_ctrl_combo(VK_C);

    let mut captured = String::new();
    for _ in 0..15 {
        std::thread::sleep(std::time::Duration::from_millis(24));
        let cur = get_clipboard_unicode();
        if !cur.is_empty() && cur != sentinel {
            captured = cur;
            break;
        }
    }

    send_single_key(VK_RIGHT, true);
    set_clipboard_unicode(&saved_clip);

    if captured.trim().is_empty() || captured.len() > 15000 {
        return Err("输入框为空".into());
    }
    Ok(captured)
}

pub fn write_text_in_place(target_hwnd: isize, new_text: &str) -> Result<(), String> {
    if target_hwnd == 0 {
        return Err("无效目标句柄".into());
    }
    let prev_clip = get_clipboard_unicode();
    set_clipboard_unicode(new_text);

    unsafe {
        let fg = GetForegroundWindow();
        if fg.0 as isize != target_hwnd {
            let _ = SetForegroundWindow(HWND(target_hwnd as *mut _));
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    }
    let _ = find_and_focus_composer_uia(target_hwnd);

    wait_modifiers_release();
    std::thread::sleep(std::time::Duration::from_millis(24));
    send_ctrl_combo(VK_A);
    std::thread::sleep(std::time::Duration::from_millis(48));
    send_ctrl_combo(VK_V);
    std::thread::sleep(std::time::Duration::from_millis(140));

    // Delayed 800ms clipboard restore so Electron's async IPC paste 100% completes first
    if !prev_clip.is_empty() && prev_clip != new_text {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(800));
            set_clipboard_unicode(&prev_clip);
        });
    }
    Ok(())
}

fn wait_modifiers_release() {
    unsafe {
        for _ in 0..20 {
            let c = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            let a = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
            let s = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            if !c && !a && !s {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

fn make_key_input(vk: VIRTUAL_KEY, up: bool, extended: bool) -> INPUT {
    unsafe {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) as u16,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }
}

fn send_ctrl_combo(vk: VIRTUAL_KEY) {
    unsafe {
        let down = [
            make_key_input(VK_CONTROL, false, false),
            make_key_input(vk, false, false),
        ];
        let _ = SendInput(&down, std::mem::size_of::<INPUT>() as i32);
        std::thread::sleep(std::time::Duration::from_millis(15));
        let up = [
            make_key_input(vk, true, false),
            make_key_input(VK_CONTROL, true, false),
        ];
        let _ = SendInput(&up, std::mem::size_of::<INPUT>() as i32);
    }
}

fn send_single_key(vk: VIRTUAL_KEY, extended: bool) {
    unsafe {
        let seq = [
            make_key_input(vk, false, extended),
            make_key_input(vk, true, extended),
        ];
        let _ = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
    }
}

fn get_clipboard_unicode() -> String {
    unsafe {
        for _ in 0..6 {
            if OpenClipboard(HWND(null_mut())).is_ok() {
                let mut out = String::new();
                if let Ok(handle) = GetClipboardData(CF_UNICODETEXT) {
                    if !handle.0.is_null() {
                        let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
                        let ptr = GlobalLock(hmem) as *const u16;
                        if !ptr.is_null() {
                            let mut len = 0usize;
                            while *ptr.add(len) != 0 && len < 65536 {
                                len += 1;
                            }
                            let slice = std::slice::from_raw_parts(ptr, len);
                            out = String::from_utf16_lossy(slice);
                            let _ = GlobalUnlock(hmem);
                        }
                    }
                }
                let _ = CloseClipboard();
                return out;
            }
            std::thread::sleep(std::time::Duration::from_millis(22));
        }
        String::new()
    }
}

fn set_clipboard_unicode(text: &str) {
    unsafe {
        let mut utf16: Vec<u16> = text.encode_utf16().collect();
        utf16.push(0);
        let bytes = utf16.len() * 2;

        for _ in 0..6 {
            if OpenClipboard(HWND(null_mut())).is_ok() {
                let _ = EmptyClipboard();
                if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                    let dst = GlobalLock(hmem) as *mut u16;
                    if !dst.is_null() {
                        copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
                        let _ = GlobalUnlock(hmem);
                        let _ = SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0));
                    }
                }
                let _ = CloseClipboard();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(22));
        }
    }
}

fn startup_vbs_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(
        Path::new(&appdata)
            .join("Microsoft\\Windows\\Start Menu\\Programs\\Startup\\SparkIn.vbs"),
    )
}

pub fn is_startup_enabled(_root_dir: &Path) -> bool {
    startup_vbs_path().map(|p| p.exists()).unwrap_or(false)
}

pub fn set_startup_enabled(root_dir: &Path, enable: bool) -> Result<(), String> {
    let Some(vbs_path) = startup_vbs_path() else {
        return Err("无法读取 Windows Startup 目录".into());
    };
    if !enable {
        if vbs_path.exists() {
            fs::remove_file(&vbs_path).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    let start_vbs = root_dir.join("start.vbs");
    if start_vbs.exists() {
        fs::copy(&start_vbs, &vbs_path).map_err(|e| e.to_string())?;
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let content = format!(
        "Set sh = CreateObject(\"WScript.Shell\")\r\nsh.Run \"\"\"{}\"\"\", 0, False\r\n",
        exe.display()
    );
    fs::write(vbs_path, content).map_err(|e| e.to_string())
}

pub fn try_wakeup_existing_instance(silent: bool) -> bool {
    unsafe {
        if let Ok(existing) = FindWindowW(w!("SparkInInlineLayeredWnd"), w!("SparkIn Inline")) {
            if !existing.0.is_null() {
                if !silent {
                    let _ = PostMessageW(existing, WM_APP_OPEN_CONSOLE, WPARAM(0), LPARAM(0));
                }
                return true;
            }
        }
    }
    false
}

pub fn configure_tray_menu_window(win: &WebviewWindow) {
    if let Ok(h) = win.hwnd() {
        let raw = HWND(h.0);
        unsafe {
            // Strip any residual Win11 frame/caption style so only our inner rounded .menu-card renders
            SetWindowLongPtrW(raw, GWL_STYLE, WS_POPUP.0 as isize);
            let ex = GetWindowLongPtrW(raw, GWL_EXSTYLE);
            SetWindowLongPtrW(
                raw,
                GWL_EXSTYLE,
                ex | (WS_EX_TOOLWINDOW.0 as isize) | (WS_EX_TOPMOST.0 as isize),
            );
            let _ = SetWindowPos(
                raw,
                HWND(null_mut()),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

pub fn focus_popup_window(win: &WebviewWindow) {
    if let Ok(h) = win.hwnd() {
        unsafe {
            let _ = SetForegroundWindow(HWND(h.0));
        }
    }
}

pub fn restore_target_focus(target_hwnd: isize) {
    if target_hwnd != 0 {
        unsafe {
            let _ = SetForegroundWindow(HWND(target_hwnd as *mut _));
        }
    }
}

pub fn get_work_area_bounds() -> (i32, i32, i32, i32) {
    unsafe {
        let mut r = RECT::default();
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut r as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && r.right > r.left
            && r.bottom > r.top
        {
            return (r.left, r.top, r.right, r.bottom);
        }
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        (0, 0, w.max(1280), (h - 48).max(720))
    }
}

pub fn get_tray_icon_pixel_size() -> usize {
    let px = unsafe { GetSystemMetrics(SM_CXSMICON) };
    if (16..=64).contains(&px) {
        px as usize
    } else {
        16
    }
}

// ---------------- Automatic Local Software Scanner (Running Windows + Installed Apps) ----------------
fn is_ignored_installer_or_system_exe(stem: &str) -> bool {
    let l = stem.to_lowercase();
    if is_system_shell_proc(&l) {
        return true;
    }
    let noise = [
        "unins000",
        "uninst",
        "uninstall",
        "setup",
        "update",
        "updater",
        "crashpad_handler",
        "msedgewebview2",
        "conhost",
        "svchost",
        "rundll32",
        "msiexec",
        "cmd",
        "wscript",
        "cscript",
        "textinputhost",
        "systemsettings",
        "promptoptimizer",
    ];
    noise.iter().any(|n| l == *n || l.starts_with("unins"))
}

fn get_process_full_path_of_hwnd(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hproc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(hproc);
        if !ok || len == 0 {
            return None;
        }
        Some(OsString::from_wide(&buf[..len as usize]).to_string_lossy().to_string())
    }
}

unsafe fn read_reg_sz_value(hkey: HKEY, value_name: windows::core::PCWSTR) -> Option<String> {
    let mut buf = [0u8; 1024];
    let mut len = buf.len() as u32;
    let mut vtype = REG_SZ;
    if RegQueryValueExW(
        hkey,
        value_name,
        None,
        Some(&mut vtype),
        Some(buf.as_mut_ptr()),
        Some(&mut len),
    )
    .is_ok()
        && len >= 2
        && (vtype == REG_SZ || vtype == REG_EXPAND_SZ)
    {
        let u16s = std::slice::from_raw_parts(buf.as_ptr() as *const u16, (len as usize) / 2);
        let s = String::from_utf16_lossy(u16s)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// Fast pure-Rust Windows Shell Link (.lnk) target .exe extractor (discovers apps on C:\, D:\, E:\, etc.)
fn extract_exe_from_lnk_bytes(bytes: &[u8]) -> Option<PathBuf> {
    // 1. Scan UTF-16LE sequences matching "[A-Za-z]:\ ... .exe"
    if bytes.len() > 20 {
        for offset in 0..2 {
            if offset >= bytes.len() {
                continue;
            }
            let count = (bytes.len() - offset) / 2;
            let mut u16s = Vec::with_capacity(160);
            for i in 0..count {
                let lo = bytes[offset + i * 2] as u16;
                let hi = bytes[offset + i * 2 + 1] as u16;
                let ch = lo | (hi << 8);
                if ch >= 0x20 && ch != 0xFFFD && ch < 0xD800 {
                    u16s.push(ch);
                } else {
                    if u16s.len() >= 10 {
                        let s = String::from_utf16_lossy(&u16s);
                        if let Some(p) = find_valid_exe_path_in_str(&s) {
                            return Some(p);
                        }
                    }
                    u16s.clear();
                }
            }
        }
    }
    // 2. Fallback: scan ASCII sequences matching "[A-Za-z]:\ ... .exe"
    let mut cur = Vec::with_capacity(160);
    for &b in bytes {
        if (0x20..0x7F).contains(&b) {
            cur.push(b);
        } else {
            if cur.len() >= 10 {
                if let Ok(s) = std::str::from_utf8(&cur) {
                    if let Some(p) = find_valid_exe_path_in_str(s) {
                        return Some(p);
                    }
                }
            }
            cur.clear();
        }
    }
    None
}

fn find_valid_exe_path_in_str(s: &str) -> Option<PathBuf> {
    let bytes = s.as_bytes();
    for i in 0..bytes.len().saturating_sub(8) {
        if bytes[i].is_ascii_alphabetic() && bytes[i + 1] == b':' && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/') {
            let sub = &s[i..];
            let lower = sub.to_lowercase();
            if let Some(end_rel) = lower.find(".exe") {
                let candidate = &sub[..end_rel + 4];
                if !candidate.to_lowercase().contains("\\windows\\system32\\")
                    && !candidate.to_lowercase().contains("\\windows\\syswow64\\")
                {
                    let p = PathBuf::from(candidate);
                    if p.exists() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

fn scan_lnk_dir_recursive(dir: &Path, depth: usize, by_proc: &mut HashMap<String, ScannedApp>) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_dir() {
            scan_lnk_dir_recursive(&p, depth + 1, by_proc);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            let disp = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if disp.to_lowercase().contains("uninstall") || disp.contains("卸载") {
                continue;
            }
            if let Ok(raw) = fs::read(&p) {
                if raw.len() <= 131072 {
                    if let Some(exe_p) = extract_exe_from_lnk_bytes(&raw) {
                        let stem = exe_p
                            .file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default();
                        if !stem.is_empty() && !is_ignored_installer_or_system_exe(&stem) {
                            let key = stem.to_lowercase();
                            if let Some(existing) = by_proc.get_mut(&key) {
                                if !disp.is_empty() && disp.chars().count() <= 36 {
                                    existing.display_name = disp;
                                }
                            } else {
                                by_proc.insert(
                                    key,
                                    ScannedApp {
                                        process_name: stem.clone(),
                                        display_name: if disp.is_empty() { stem } else { disp },
                                        exe_path: exe_p.to_string_lossy().to_string(),
                                        source: "startmenu".into(),
                                        is_running: false,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

fn extract_exe_from_display_icon(raw: &str) -> Option<PathBuf> {
    let s = raw.trim().trim_matches('"');
    let before_comma = s.split(',').next().unwrap_or(s).trim().trim_matches('"');
    let lower = before_comma.to_lowercase();
    let exe_end = lower.find(".exe")?;
    let exe_str = &before_comma[..exe_end + 4];
    let p = PathBuf::from(exe_str);
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

pub fn scan_windows_local_apps() -> Vec<ScannedApp> {
    let mut by_proc: HashMap<String, ScannedApp> = HashMap::new();

    // 1. Live running processes via EnumWindows (passes local Vec via LPARAM -> zero static Mutex!)
    type LiveTuple = (String, String, String);
    let mut live_items: Vec<LiveTuple> = Vec::new();
    unsafe extern "system" fn enum_top_cb(
        hwnd: HWND,
        lparam: LPARAM,
    ) -> windows::Win32::Foundation::BOOL {
        let mut tbuf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, &mut tbuf);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&tbuf[..tlen as usize]).trim().to_string()
        } else {
            String::new()
        };
        if title != "Program Manager" && title != "Windows 默认锁屏界面" {
            if let Some(full) = get_process_full_path_of_hwnd(hwnd) {
                if let Some(stem) = Path::new(&full).file_stem().map(|s| s.to_string_lossy().to_string()) {
                    if !is_ignored_installer_or_system_exe(&stem) && lparam.0 != 0 {
                        let vec_ref = &mut *(lparam.0 as *mut Vec<LiveTuple>);
                        vec_ref.push((stem, title, full));
                    }
                }
            }
        }
        windows::Win32::Foundation::BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(
            Some(enum_top_cb),
            LPARAM(&mut live_items as *mut Vec<LiveTuple> as isize),
        );
    }

    for (stem, title, full) in live_items {
        let key = stem.to_lowercase();
        by_proc.entry(key).or_insert_with(|| ScannedApp {
            process_name: stem.clone(),
            display_name: if title.is_empty() || title.chars().count() > 36 {
                stem
            } else {
                title
            },
            exe_path: full,
            source: "running".into(),
            is_running: true,
        });
    }

    // 2. Start Menu & Desktop .lnk shortcuts (discovers apps across C:\, D:\, E:\, etc.)
    if let Ok(appdata) = std::env::var("APPDATA") {
        let user_sm = Path::new(&appdata).join("Microsoft\\Windows\\Start Menu\\Programs");
        scan_lnk_dir_recursive(&user_sm, 0, &mut by_proc);
    }
    if let Ok(progdata) = std::env::var("ProgramData") {
        let common_sm = Path::new(&progdata).join("Microsoft\\Windows\\Start Menu\\Programs");
        scan_lnk_dir_recursive(&common_sm, 0, &mut by_proc);
    }
    if let Ok(userprof) = std::env::var("USERPROFILE") {
        let desk = Path::new(&userprof).join("Desktop");
        scan_lnk_dir_recursive(&desk, 2, &mut by_proc);

        // WorkBuddy custom user installation directory detection
        for wb_dir in &[
            Path::new(&userprof).join(".workbuddy-ai"),
            Path::new(&userprof).join("WorkBuddy AI"),
        ] {
            if wb_dir.exists() {
                by_proc.entry("workbuddy".into()).or_insert_with(|| ScannedApp {
                    process_name: "WorkBuddy".into(),
                    display_name: "WorkBuddy".into(),
                    exe_path: wb_dir.to_string_lossy().to_string(),
                    source: "userdir".into(),
                    is_running: false,
                });
            }
        }
    }

    // 3. WindowsApps MSIX execution aliases (ChatGPT / Codex / Claude / Slack / Notion Store apps)
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let win_apps = Path::new(&local_app).join("Microsoft\\WindowsApps");
        if let Ok(files) = fs::read_dir(&win_apps) {
            for f in files.flatten() {
                let fp = f.path();
                if fp
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("exe"))
                    .unwrap_or(false)
                {
                    let stem = fp
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if !stem.is_empty() {
                        let key = stem.to_lowercase();
                        by_proc.entry(key).or_insert_with(|| ScannedApp {
                            process_name: stem.clone(),
                            display_name: stem,
                            exe_path: fp.to_string_lossy().to_string(),
                            source: "msix".into(),
                            is_running: false,
                        });
                    }
                }
            }
        }
    }

    // 4. Common well-known installation paths (Chrome, Edge, WeChat, etc.)
    let mut known_paths: Vec<PathBuf> = Vec::new();
    if let Ok(pf) = std::env::var("ProgramFiles") {
        let b = Path::new(&pf);
        known_paths.push(b.join("Google\\Chrome\\Application\\chrome.exe"));
        known_paths.push(b.join("Microsoft\\Edge\\Application\\msedge.exe"));
        known_paths.push(b.join("Mozilla Firefox\\firefox.exe"));
        known_paths.push(b.join("Tencent\\Weixin\\Weixin.exe"));
        known_paths.push(b.join("Tencent\\WeChat\\WeChat.exe"));
    }
    if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
        let b = Path::new(&pf86);
        known_paths.push(b.join("Microsoft\\Edge\\Application\\msedge.exe"));
        known_paths.push(b.join("Google\\Chrome\\Application\\chrome.exe"));
        known_paths.push(b.join("Tencent\\Weixin\\Weixin.exe"));
        known_paths.push(b.join("Tencent\\WeChat\\WeChat.exe"));
        known_paths.push(b.join("WXWork\\WXWork.exe"));
        known_paths.push(b.join("DingDing\\DingtalkLauncher.exe"));
    }
    for kp in known_paths {
        if kp.exists() {
            if let Some(stem) = kp.file_stem().map(|s| s.to_string_lossy().to_string()) {
                let key = stem.to_lowercase();
                by_proc.entry(key).or_insert_with(|| ScannedApp {
                    process_name: stem.clone(),
                    display_name: stem,
                    exe_path: kp.to_string_lossy().to_string(),
                    source: "programfiles".into(),
                    is_running: false,
                });
            }
        }
    }

    // 5. Per-user installed apps in %LOCALAPPDATA%\Programs\* (Antigravity, Cursor, VS Code, Windsurf, CC Switch, etc.)
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let progs = Path::new(&local_app).join("Programs");
        if let Ok(entries) = fs::read_dir(&progs) {
            for dir_ent in entries.flatten() {
                let dpath = dir_ent.path();
                if dpath.is_dir() {
                    let folder_name = dpath
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if let Ok(files) = fs::read_dir(&dpath) {
                        for f in files.flatten() {
                            let fp = f.path();
                            if fp
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|e| e.eq_ignore_ascii_case("exe"))
                                .unwrap_or(false)
                            {
                                let stem = fp
                                    .file_stem()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                if !stem.is_empty() && !is_ignored_installer_or_system_exe(&stem) {
                                    let key = stem.to_lowercase();
                                    by_proc.entry(key).or_insert_with(|| ScannedApp {
                                        process_name: stem.clone(),
                                        display_name: if folder_name.is_empty() {
                                            stem
                                        } else {
                                            folder_name.clone()
                                        },
                                        exe_path: fp.to_string_lossy().to_string(),
                                        source: "programs".into(),
                                        is_running: false,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Windows Registry Uninstall keys (HKCU + HKLM 64-bit & WOW6432Node)
    let hives = [
        (HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ];
    for (hive, sub_path) in hives {
        unsafe {
            let wide_path: Vec<u16> = format!("{}\0", sub_path).encode_utf16().collect();
            let mut root_key = HKEY::default();
            if RegOpenKeyExW(
                hive,
                windows::core::PCWSTR(wide_path.as_ptr()),
                0,
                KEY_READ,
                &mut root_key,
            )
            .is_err()
            {
                continue;
            }

            let mut idx = 0u32;
            loop {
                let mut sub_name = [0u16; 256];
                let mut sub_len = sub_name.len() as u32;
                if RegEnumKeyExW(
                    root_key,
                    idx,
                    PWSTR(sub_name.as_mut_ptr()),
                    &mut sub_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
                .is_err()
                {
                    break;
                }
                idx += 1;
                if idx > 400 {
                    break;
                }

                let sub_str = String::from_utf16_lossy(&sub_name[..sub_len as usize]);
                let child_wide: Vec<u16> = format!("{}\\{}\0", sub_path, sub_str).encode_utf16().collect();
                let mut item_key = HKEY::default();
                if RegOpenKeyExW(
                    hive,
                    windows::core::PCWSTR(child_wide.as_ptr()),
                    0,
                    KEY_READ,
                    &mut item_key,
                )
                .is_ok()
                {
                    if let (Some(disp_name), Some(icon_raw)) = (
                        read_reg_sz_value(item_key, w!("DisplayName")),
                        read_reg_sz_value(item_key, w!("DisplayIcon")),
                    ) {
                        if let Some(exe_p) = extract_exe_from_display_icon(&icon_raw) {
                            let stem = exe_p
                                .file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            if !stem.is_empty() && !is_ignored_installer_or_system_exe(&stem) {
                                let key = stem.to_lowercase();
                                if let Some(existing) = by_proc.get_mut(&key) {
                                    // Upgrade raw window title with clean official DisplayName
                                    if disp_name.chars().count() <= 36 {
                                        existing.display_name = disp_name;
                                    }
                                } else {
                                    by_proc.insert(
                                        key,
                                        ScannedApp {
                                            process_name: stem,
                                            display_name: disp_name,
                                            exe_path: exe_p.to_string_lossy().to_string(),
                                            source: "registry".into(),
                                            is_running: false,
                                        },
                                    );
                                }
                            }
                        }
                    }
                    let _ = RegCloseKey(item_key);
                }
            }
            let _ = RegCloseKey(root_key);
        }
    }

    by_proc.into_values().collect()
}

pub fn promote_tray_icon_win11() {
    promote_tray_icon_win11_once();
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(850));
        promote_tray_icon_win11_once();
    });
}

fn promote_tray_icon_win11_once() {
    unsafe {
        let mut root_key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\NotifyIconSettings"),
            0,
            KEY_READ,
            &mut root_key,
        )
        .is_err()
        {
            return;
        }

        let mut idx = 0u32;
        loop {
            let mut sub_name = [0u16; 256];
            let mut sub_len = sub_name.len() as u32;
            if RegEnumKeyExW(
                root_key,
                idx,
                PWSTR(sub_name.as_mut_ptr()),
                &mut sub_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            idx += 1;

            let sub_str = String::from_utf16_lossy(&sub_name[..sub_len as usize]);
            let full_sub: Vec<u16> = format!("Control Panel\\NotifyIconSettings\\{}\0", sub_str)
                .encode_utf16()
                .collect();

            let mut sub_key = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(full_sub.as_ptr()),
                0,
                KEY_READ | KEY_SET_VALUE,
                &mut sub_key,
            )
            .is_ok()
            {
                let mut val_buf = [0u8; 1024];
                let mut val_len = val_buf.len() as u32;
                let mut val_type = REG_SZ;
                if RegQueryValueExW(
                    sub_key,
                    w!("ExecutablePath"),
                    None,
                    Some(&mut val_type),
                    Some(val_buf.as_mut_ptr()),
                    Some(&mut val_len),
                )
                .is_ok()
                    && val_len >= 2
                {
                    let u16s = std::slice::from_raw_parts(
                        val_buf.as_ptr() as *const u16,
                        (val_len as usize) / 2,
                    );
                    let path_s = String::from_utf16_lossy(u16s).to_lowercase();
                    if path_s.contains("sparkin.exe") {
                        let one: u32 = 1;
                        let bytes = one.to_le_bytes();
                        let _ = RegSetValueExW(
                            sub_key,
                            w!("IsPromoted"),
                            0,
                            REG_DWORD,
                            Some(&bytes),
                        );
                    }
                }
                let _ = RegCloseKey(sub_key);
            }
        }
        let _ = RegCloseKey(root_key);
    }
}
