// macOS Native Accessibility, Composer Toolbar Band Slotting, Global Hotkeys & In-Place Adapter
// - Zero `osascript` subprocesses
// - Native NSWorkspace + CGWindowListCopyWindowInfo (supports layer 0..=10 normal & companion panels)
// - Spatial-Envelope & Toolbar Band Gap Slotting (`find_best_band_slot`): snaps SparkIn onto the
//   composer action toolbar row (left of right-side send/mic/mode cluster) across Antigravity,
//   Codex/ChatGPT, OpenCode, Cursor, Trae, Qoder, Claude, Chrome, Safari, Edge, etc.
// - Carbon HIToolbox global hotkeys: dynamic Option+E (Alt+E) on target apps + global Ctrl+Option+E
// - Private-source CGEvent synthesis (immune to physical Option/Ctrl modifier bleed during hotkeys)

#![allow(unexpected_cfgs)]

use crate::config::{RunLogEntry, RuntimeStore};
use crate::platform::{is_im_process_name, ForegroundPoll, TargetSceneInfo};
use objc::rc::autoreleasepool;
use objc::runtime::{Object, BOOL, NO};
use objc::{class, msg_send, sel, sel_impl};
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_void, CStr};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, WebviewWindow};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFArrayRef = *const c_void;
type CFNumberRef = *const c_void;
type CFBooleanRef = *const c_void;
type AXUIElementRef = *const c_void;
type AXValueRef = *const c_void;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: i32 = 3;

const K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY: u32 = 1 << 0;
const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;

const K_AX_VALUE_TYPE_CGPOINT: u32 = 1;
const K_AX_VALUE_TYPE_CGSIZE: u32 = 2;

// Private CGEventSource (-1) prevents physical Option/Ctrl keys held during Option+E from bleeding into Cmd+A/C/V!
const K_CG_EVENT_SOURCE_STATE_PRIVATE: i32 = -1;
const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
const K_CG_MOUSE_BUTTON_LEFT: u32 = 0;

const VK_ANSI_A: u16 = 0x00;
const VK_ANSI_C: u16 = 0x08;
const VK_ANSI_V: u16 = 0x09;
const VK_ANSI_E: u32 = 0x0E;
const VK_RIGHT_ARROW: u16 = 0x7C; // 124

// Carbon HIToolbox hotkey constants
const K_EVENT_CLASS_KEYBOARD: u32 = 0x6b65_7962; // 'keyb'
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = 0x2d2d_2d2d; // '----'
const TYPE_EVENT_HOT_KEY_ID: u32 = 0x686b_6964; // 'hkid'
const CARBON_OPTION_KEY: u32 = 1 << 11; // 0x0800
const CARBON_CONTROL_KEY: u32 = 1 << 12; // 0x1000
const HOTKEY_SIG_SPARKIN: u32 = 0x5350_4b4e; // 'SPKN'
const HOTKEY_ID_ALT_E: u32 = 1;
const HOTKEY_ID_CTRL_ALT_E: u32 = 2;

const SLOT_SIZE_PT: f64 = 36.0;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: CFTypeRef;
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFBooleanGetValue(boolean: CFBooleanRef) -> bool;
    fn CFArrayGetCount(the_array: CFArrayRef) -> isize;
    fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: isize) -> *const c_void;
    fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFNumberGetValue(number: CFNumberRef, the_type: i32, value_ptr: *mut c_void) -> bool;
    fn CFStringCreateWithBytes(
        alloc: CFTypeRef,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: bool,
    ) -> CFStringRef;
    fn CFStringGetLength(the_string: CFStringRef) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut CGRect) -> bool;
    fn CGEventSourceCreate(state_id: i32) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(
        source: *mut c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *mut c_void;
    fn CGEventCreateMouseEvent(
        source: *mut c_void,
        mouse_type: u32,
        mouse_cursor_position: CGPoint,
        mouse_button: u32,
    ) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> i32;
    fn AXValueGetValue(value: AXValueRef, the_type: u32, value_ptr: *mut c_void) -> bool;
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        in_target: *mut c_void,
        in_handler: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
        in_num_types: u32,
        in_list: *const EventTypeSpec,
        in_user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        in_hot_key_code: u32,
        in_hot_key_modifiers: u32,
        in_hot_key_id: EventHotKeyID,
        in_hot_key_target: *mut c_void,
        in_options: u32,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(in_hot_key: *mut c_void) -> i32;
    fn GetEventParameter(
        in_event: *mut c_void,
        in_name: u32,
        in_desired_type: u32,
        out_actual_type: *mut u32,
        in_buffer_size: u32,
        out_actual_size: *mut u32,
        out_data: *mut c_void,
    ) -> i32;
}

struct MacSharedHandles {
    app: AppHandle,
    store: Arc<RuntimeStore>,
}

struct SendPtr(*mut c_void);
unsafe impl Send for SendPtr {}

#[derive(Clone, Debug)]
struct MacSlotCache {
    found_composer: bool,
    slot_x: i32,
    slot_y: i32,
    composer_rect: Option<(f64, f64, f64, f64)>,
    has_draft: bool,
    any_ax_nodes: bool,
    win_rect: (i32, i32, i32, i32),
    last_probed: Instant,
}

static MAC_HANDLES: OnceLock<MacSharedHandles> = OnceLock::new();
static ALT_E_HOTKEY_REF: OnceLock<Mutex<Option<SendPtr>>> = OnceLock::new();
static ALT_E_ENABLED: AtomicBool = AtomicBool::new(false);
static TARGET_META_CACHE: OnceLock<Mutex<HashMap<i32, (String, String)>>> = OnceLock::new();
static LAST_INLINE_CLICK: OnceLock<Mutex<Instant>> = OnceLock::new();
static MANUAL_AX_PIDS: OnceLock<Mutex<HashSet<i32>>> = OnceLock::new();
static MAC_SLOT_CACHE: OnceLock<Mutex<HashMap<i32, MacSlotCache>>> = OnceLock::new();

fn is_browser_process(proc_name: &str) -> bool {
    let lower = proc_name.trim().to_lowercase();
    matches!(
        lower.as_str(),
        "chrome"
            | "google chrome"
            | "safari"
            | "msedge"
            | "microsoft edge"
            | "arc"
            | "brave browser"
            | "firefox"
    )
}

fn cfstr(s: &str) -> CFStringRef {
    unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            s.as_ptr(),
            s.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            false,
        )
    }
}

unsafe fn cfstring_to_string(cf: CFStringRef) -> Option<String> {
    if cf.is_null() {
        return None;
    }
    let len = CFStringGetLength(cf);
    if len <= 0 {
        return Some(String::new());
    }
    let max_sz = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) + 2;
    let mut buf = vec![0u8; max_sz as usize];
    if CFStringGetCString(
        cf,
        buf.as_mut_ptr() as *mut c_char,
        max_sz,
        K_CF_STRING_ENCODING_UTF8,
    ) {
        let cstr = CStr::from_ptr(buf.as_ptr() as *const c_char);
        Some(cstr.to_string_lossy().into_owned())
    } else {
        None
    }
}

unsafe fn nsstring_to_string(ns: *mut Object) -> String {
    if ns.is_null() {
        return String::new();
    }
    let utf8: *const c_char = msg_send![ns, UTF8String];
    if utf8.is_null() {
        return String::new();
    }
    CStr::from_ptr(utf8).to_string_lossy().into_owned()
}

pub fn ax_is_trusted(prompt_if_needed: bool) -> bool {
    unsafe {
        if AXIsProcessTrusted() {
            return true;
        }
        if prompt_if_needed {
            let keys = [kAXTrustedCheckOptionPrompt];
            let vals = [kCFBooleanTrue];
            let opts = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const c_void,
            );
            let trusted = AXIsProcessTrustedWithOptions(opts);
            if !opts.is_null() {
                CFRelease(opts);
            }
            return trusted;
        }
        false
    }
}

extern "C" fn carbon_hotkey_handler(
    _next_handler: *mut c_void,
    the_event: *mut c_void,
    _user_data: *mut c_void,
) -> i32 {
    unsafe {
        let mut hk_id = EventHotKeyID::default();
        let status = GetEventParameter(
            the_event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>() as u32,
            std::ptr::null_mut(),
            &mut hk_id as *mut EventHotKeyID as *mut c_void,
        );
        if status == 0 && hk_id.signature == HOTKEY_SIG_SPARKIN {
            if let Some(sh) = MAC_HANDLES.get() {
                if hk_id.id == HOTKEY_ID_CTRL_ALT_E {
                    if let Some((pid, _, _, _, _)) = query_frontmost_app_meta() {
                        if pid > 0 && pid != std::process::id() as i32 {
                            *sh.store.last_active_target_hwnd.write().unwrap() = pid as isize;
                        }
                    }
                }
                if !*sh.store.is_busy.read().unwrap() {
                    let _ = sh.app.emit("trigger-enhance", ());
                }
            }
        }
    }
    0
}

fn set_alt_e_hotkey_enabled(enable: bool) {
    let prev = ALT_E_ENABLED.swap(enable, Ordering::SeqCst);
    if prev == enable {
        return;
    }
    let Some(sh) = MAC_HANDLES.get() else {
        return;
    };
    let _ = sh.app.run_on_main_thread(move || unsafe {
        let lock = ALT_E_HOTKEY_REF.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = lock.lock() {
            if enable {
                if guard.is_none() {
                    let target = GetApplicationEventTarget();
                    let hk_id = EventHotKeyID {
                        signature: HOTKEY_SIG_SPARKIN,
                        id: HOTKEY_ID_ALT_E,
                    };
                    let mut hk_ref: *mut c_void = std::ptr::null_mut();
                    let st = RegisterEventHotKey(
                        VK_ANSI_E,
                        CARBON_OPTION_KEY,
                        hk_id,
                        target,
                        0,
                        &mut hk_ref,
                    );
                    if st == 0 && !hk_ref.is_null() {
                        *guard = Some(SendPtr(hk_ref));
                    }
                }
            } else if let Some(ptr) = guard.take() {
                let _ = UnregisterEventHotKey(ptr.0);
            }
        }
    });
}

pub fn on_inline_window_focused(window: &tauri::Window) {
    let Ok(ns_win_raw) = window.ns_window() else {
        return;
    };
    let (inside, is_right) = autoreleasepool(|| unsafe {
        let ns_win = ns_win_raw as *mut Object;
        if ns_win.is_null() {
            return (false, false);
        }
        let frame: CGRect = msg_send![ns_win, frame];
        let mouse: CGPoint = msg_send![class!(NSEvent), mouseLocation];
        let pad = 14.0;
        let hit = mouse.x >= frame.origin.x - pad
            && mouse.x <= frame.origin.x + frame.size.width + pad
            && mouse.y >= frame.origin.y - pad
            && mouse.y <= frame.origin.y + frame.size.height + pad;
        let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
        let mods: usize = msg_send![class!(NSEvent), modifierFlags];
        let right = (buttons & 2) != 0 || ((buttons & 1) != 0 && (mods & (1 << 18)) != 0);
        (hit, right)
    });

    let Some(sh) = MAC_HANDLES.get() else {
        return;
    };
    let target_hwnd = *sh.store.last_active_target_hwnd.read().unwrap();

    if !inside {
        if target_hwnd > 0 {
            std::thread::spawn(move || restore_target_focus(target_hwnd));
        }
        return;
    }

    let lock = LAST_INLINE_CLICK.get_or_init(|| Mutex::new(Instant::now() - Duration::from_secs(5)));
    if let Ok(mut last) = lock.lock() {
        if last.elapsed() < Duration::from_millis(380) {
            return;
        }
        *last = Instant::now();
    }

    let app = sh.app.clone();
    let store = sh.store.clone();
    if is_right {
        let has_snap = !store.snapshot_original_draft.read().unwrap().is_empty();
        if has_snap {
            let _ = app.emit("restore-original", ());
        } else if target_hwnd > 0 {
            std::thread::spawn(move || restore_target_focus(target_hwnd));
        }
    } else if !*store.is_busy.read().unwrap() {
        // Trigger enhance directly; capture_draft_from_target handles restore_target_focus cleanly without thread races!
        let _ = app.emit("trigger-enhance", ());
    } else if target_hwnd > 0 {
        std::thread::spawn(move || restore_target_focus(target_hwnd));
    }
}

pub fn setup_inline_window(app: &AppHandle, inline_win: &WebviewWindow, store: Arc<RuntimeStore>) {
    let _ = inline_win.set_always_on_top(true);
    let _ = inline_win.set_visible_on_all_workspaces(true);

    if let Ok(ns_win_raw) = inline_win.ns_window() {
        unsafe {
            autoreleasepool(|| {
                let ns_win = ns_win_raw as *mut Object;
                if !ns_win.is_null() {
                    // Disable macOS WindowServer alpha-contour shadow caching so `#icon-idle`'s
                    // 3-star silhouette shadow never ghosts behind the rotating `#icon-spinner` arc!
                    let _: () = msg_send![ns_win, setOpaque: NO];
                    let clear_color: *mut Object = msg_send![class!(NSColor), clearColor];
                    if !clear_color.is_null() {
                        let _: () = msg_send![ns_win, setBackgroundColor: clear_color];
                    }
                    let _: () = msg_send![ns_win, setHasShadow: NO];
                    let _: () = msg_send![ns_win, invalidateShadow];
                    let _: () = msg_send![ns_win, setHidesOnDeactivate: NO];
                    let behavior: usize = (1 << 0) | (1 << 4) | (1 << 6) | (1 << 8);
                    let _: () = msg_send![ns_win, setCollectionBehavior: behavior];
                }
            });
        }
    }

    let _ = MAC_HANDLES.set(MacSharedHandles {
        app: app.clone(),
        store,
    });

    let _ = app.run_on_main_thread(move || unsafe {
        let target = GetApplicationEventTarget();
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        let mut handler_ref: *mut c_void = std::ptr::null_mut();
        let _ = InstallEventHandler(
            target,
            carbon_hotkey_handler,
            1,
            &spec,
            std::ptr::null_mut(),
            &mut handler_ref,
        );

        let hk_global_id = EventHotKeyID {
            signature: HOTKEY_SIG_SPARKIN,
            id: HOTKEY_ID_CTRL_ALT_E,
        };
        let mut global_ref: *mut c_void = std::ptr::null_mut();
        let _ = RegisterEventHotKey(
            VK_ANSI_E,
            CARBON_CONTROL_KEY | CARBON_OPTION_KEY,
            hk_global_id,
            target,
            0,
            &mut global_ref,
        );
    });

    // Prompt macOS Accessibility onboarding once on startup if not yet trusted
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(600));
        let _ = ax_is_trusted(true);
    });
}

fn query_frontmost_app_meta() -> Option<(i32, String, String, String, String)> {
    autoreleasepool(|| unsafe {
        let ws: *mut Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        if ws.is_null() {
            return None;
        }
        let front: *mut Object = msg_send![ws, frontmostApplication];
        if front.is_null() {
            return None;
        }
        let pid: i32 = msg_send![front, processIdentifier];
        if pid <= 0 {
            return None;
        }
        let bundle_id = nsstring_to_string(msg_send![front, bundleIdentifier]);
        let localized = nsstring_to_string(msg_send![front, localizedName]);

        let mut exec_name = String::new();
        let exec_url: *mut Object = msg_send![front, executableURL];
        if !exec_url.is_null() {
            let last: *mut Object = msg_send![exec_url, lastPathComponent];
            exec_name = nsstring_to_string(last);
        }

        let mut bundle_stem = String::new();
        let bundle_url: *mut Object = msg_send![front, bundleURL];
        if !bundle_url.is_null() {
            let no_ext: *mut Object = msg_send![bundle_url, URLByDeletingPathExtension];
            if !no_ext.is_null() {
                let last: *mut Object = msg_send![no_ext, lastPathComponent];
                bundle_stem = nsstring_to_string(last);
            }
        }

        Some((pid, bundle_id, exec_name, bundle_stem, localized))
    })
}

/// Find the frontmost visible window bounds (x, y, w, h) and title for `target_pid`.
/// Accepts layer 0..=10 so floating Spotlight / Quick-Chat companion panels (Codex, Claude, ChatGPT) also work!
fn query_front_window_for_pid(target_pid: i32) -> Option<((i32, i32, i32, i32), String)> {
    unsafe {
        let opts = K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS;
        let arr = CGWindowListCopyWindowInfo(opts, 0);
        if arr.is_null() {
            return None;
        }

        let k_owner_pid = cfstr("kCGWindowOwnerPID");
        let k_layer = cfstr("kCGWindowLayer");
        let k_bounds = cfstr("kCGWindowBounds");
        let k_name = cfstr("kCGWindowName");

        let count = CFArrayGetCount(arr);
        let mut found: Option<((i32, i32, i32, i32), String)> = None;

        for i in 0..count {
            let dict = CFArrayGetValueAtIndex(arr, i) as CFDictionaryRef;
            if dict.is_null() {
                continue;
            }

            let pid_ref = CFDictionaryGetValue(dict, k_owner_pid) as CFNumberRef;
            if pid_ref.is_null() {
                continue;
            }
            let mut owner_pid: i32 = 0;
            if !CFNumberGetValue(
                pid_ref,
                K_CF_NUMBER_SINT32_TYPE,
                &mut owner_pid as *mut i32 as *mut c_void,
            ) || owner_pid != target_pid
            {
                continue;
            }

            let layer_ref = CFDictionaryGetValue(dict, k_layer) as CFNumberRef;
            let mut layer: i32 = 0;
            if !layer_ref.is_null() {
                let _ = CFNumberGetValue(
                    layer_ref,
                    K_CF_NUMBER_SINT32_TYPE,
                    &mut layer as *mut i32 as *mut c_void,
                );
            }
            if !(0..=10).contains(&layer) {
                continue;
            }

            let bounds_ref = CFDictionaryGetValue(dict, k_bounds) as CFDictionaryRef;
            if bounds_ref.is_null() {
                continue;
            }
            let mut rect = CGRect::default();
            if !CGRectMakeWithDictionaryRepresentation(bounds_ref, &mut rect) {
                continue;
            }

            let ww = rect.size.width.round() as i32;
            let wh = rect.size.height.round() as i32;
            if ww < 200 || wh < 88 {
                continue;
            }

            let wx = rect.origin.x.round() as i32;
            let wy = rect.origin.y.round() as i32;

            let name_ref = CFDictionaryGetValue(dict, k_name) as CFStringRef;
            let title = cfstring_to_string(name_ref).unwrap_or_default();

            found = Some(((wx, wy, ww, wh), title));
            break;
        }

        CFRelease(k_name);
        CFRelease(k_bounds);
        CFRelease(k_layer);
        CFRelease(k_owner_pid);
        CFRelease(arr);

        found
    }
}

unsafe fn ax_copy_attr(el: AXUIElementRef, attr_name: &str) -> Option<CFTypeRef> {
    let attr = cfstr(attr_name);
    let mut val: CFTypeRef = std::ptr::null();
    let err = AXUIElementCopyAttributeValue(el, attr, &mut val);
    CFRelease(attr);
    if err == 0 && !val.is_null() {
        Some(val)
    } else {
        None
    }
}

unsafe fn ax_copy_string_attr(el: AXUIElementRef, attr_name: &str) -> Option<String> {
    let val = ax_copy_attr(el, attr_name)?;
    let s = cfstring_to_string(val);
    CFRelease(val);
    s
}

unsafe fn ax_copy_bool_attr(el: AXUIElementRef, attr_name: &str) -> Option<bool> {
    let val = ax_copy_attr(el, attr_name)?;
    let b = CFBooleanGetValue(val);
    CFRelease(val);
    Some(b)
}

unsafe fn ax_copy_rect(el: AXUIElementRef) -> Option<(f64, f64, f64, f64)> {
    let pos_val = ax_copy_attr(el, "AXPosition")?;
    let mut pt = CGPoint::default();
    let ok_p = AXValueGetValue(
        pos_val,
        K_AX_VALUE_TYPE_CGPOINT,
        &mut pt as *mut CGPoint as *mut c_void,
    );
    CFRelease(pos_val);
    if !ok_p {
        return None;
    }

    let sz_val = ax_copy_attr(el, "AXSize")?;
    let mut sz = CGSize::default();
    let ok_s = AXValueGetValue(
        sz_val,
        K_AX_VALUE_TYPE_CGSIZE,
        &mut sz as *mut CGSize as *mut c_void,
    );
    CFRelease(sz_val);
    if !ok_s {
        return None;
    }
    Some((pt.x, pt.y, sz.width, sz.height))
}

unsafe fn ax_copy_children(el: AXUIElementRef) -> Vec<AXUIElementRef> {
    let Some(arr) = ax_copy_attr(el, "AXChildren") else {
        return Vec::new();
    };
    let count = CFArrayGetCount(arr);
    let mut out = Vec::with_capacity(count.clamp(0, 128) as usize);
    for i in 0..count {
        let item = CFArrayGetValueAtIndex(arr, i);
        if !item.is_null() {
            CFRetain(item);
            out.push(item);
        }
    }
    CFRelease(arr);
    out
}

unsafe fn ax_has_web_area_ancestor(el: AXUIElementRef) -> bool {
    let mut cur = el;
    let mut owned = false;
    for _ in 0..18 {
        if let Some(role) = ax_copy_string_attr(cur, "AXRole") {
            if role == "AXWebArea" {
                if owned {
                    CFRelease(cur);
                }
                return true;
            }
        }
        let Some(parent) = ax_copy_attr(cur, "AXParent") else {
            if owned {
                CFRelease(cur);
            }
            return false;
        };
        if owned {
            CFRelease(cur);
        }
        cur = parent;
        owned = true;
    }
    if owned {
        CFRelease(cur);
    }
    false
}

unsafe fn ensure_manual_accessibility(pid: i32, app_el: AXUIElementRef) {
    let lock = MANUAL_AX_PIDS.get_or_init(|| Mutex::new(HashSet::new()));
    if let Ok(mut set) = lock.lock() {
        if set.insert(pid) {
            let attr = cfstr("AXManualAccessibility");
            let _ = AXUIElementSetAttributeValue(app_el, attr, kCFBooleanTrue);
            CFRelease(attr);
        }
    }
}

/// Merge touching toolbar button clusters and choose the cleanest rightmost slot
/// immediately to the left of the right-side action cluster (Send / Mic / Mode / Turbo).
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

    let mut clusters: Vec<(f64, f64, f64, bool)> = Vec::new();
    for (l, r, cy, is_btn) in sorted {
        if let Some(last) = clusters.last_mut() {
            if l <= last.1 + 16.0 {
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

    // Note: inline.html centers a 16x16 SVG inside a 36x36 transparent window (10px transparent margin per side),
    // so snapping `sx = gap_r - SLOT_SIZE_PT + 4.0` yields a crisp ~12px visual glyph gap next to the right cluster!
    let min_gap = SLOT_SIZE_PT - 2.0;

    // 1. Prefer the rightmost inter-cluster gap that fits SLOT_SIZE_PT
    for pair in clusters.windows(2).rev() {
        let gap_l = pair[0].1;
        let gap_r = pair[1].0;
        let gap_w = gap_r - gap_l;
        if gap_w >= min_gap {
            let sx = (gap_r - SLOT_SIZE_PT + 4.0).max(gap_l - 2.0);
            let cy = pair[1].2;
            return Some((sx, cy - SLOT_SIZE_PT * 0.5));
        }
    }

    // 2. All controls on right half -> place immediately to the left of the first control
    let first = clusters[0];
    if first.0 - band_left >= min_gap {
        return Some(((first.0 - SLOT_SIZE_PT + 4.0).max(band_left), first.2 - SLOT_SIZE_PT * 0.5));
    }

    // 3. All controls on left half -> place near the right edge of the band
    let last = clusters[clusters.len() - 1];
    if band_right - last.1 >= min_gap {
        return Some((band_right - SLOT_SIZE_PT, last.2 - SLOT_SIZE_PT * 0.5));
    }

    None
}

unsafe fn select_ax_window_for_bounds(
    app_el: AXUIElementRef,
    win_rect: (i32, i32, i32, i32),
) -> Option<AXUIElementRef> {
    let (wx, wy, ww, wh) = win_rect;
    for attr in ["AXFocusedWindow", "AXMainWindow"] {
        if let Some(w) = ax_copy_attr(app_el, attr) {
            if let Some((x, y, rw, rh)) = ax_copy_rect(w) {
                if (x - wx as f64).abs() < 64.0
                    && (y - wy as f64).abs() < 64.0
                    && (rw - ww as f64).abs() < 80.0
                    && (rh - wh as f64).abs() < 80.0
                {
                    return Some(w);
                }
            }
            CFRelease(w);
        }
    }

    if let Some(arr) = ax_copy_attr(app_el, "AXWindows") {
        let count = CFArrayGetCount(arr);
        let mut best: Option<AXUIElementRef> = None;
        for i in 0..count {
            let item = CFArrayGetValueAtIndex(arr, i);
            if item.is_null() {
                continue;
            }
            if let Some((x, y, rw, rh)) = ax_copy_rect(item) {
                if (x - wx as f64).abs() < 64.0
                    && (y - wy as f64).abs() < 64.0
                    && (rw - ww as f64).abs() < 80.0
                    && (rh - wh as f64).abs() < 80.0
                {
                    CFRetain(item);
                    best = Some(item);
                    break;
                }
            }
        }
        CFRelease(arr);
        if best.is_some() {
            return best;
        }
    }

    ax_copy_attr(app_el, "AXFocusedWindow").or_else(|| ax_copy_attr(app_el, "AXMainWindow"))
}

struct FocusedAxInputInfo {
    bounds: Option<(f64, f64, f64, f64)>,
    native_value: Option<String>,
    in_web_area: bool,
}

fn query_focused_ax_input(pid: i32) -> Option<FocusedAxInputInfo> {
    if !ax_is_trusted(false) {
        return None;
    }
    unsafe {
        let app_el = AXUIElementCreateApplication(pid);
        if app_el.is_null() {
            return None;
        }
        ensure_manual_accessibility(pid, app_el);
        let Some(mut cur) = ax_copy_attr(app_el, "AXFocusedUIElement") else {
            CFRelease(app_el);
            return None;
        };
        CFRelease(app_el);

        // Climb up to 4 AXParent hops in case focus sits on an inner text/group node inside contenteditable
        let mut target_el: Option<AXUIElementRef> = None;
        for _ in 0..5 {
            let role = ax_copy_string_attr(cur, "AXRole").unwrap_or_default();
            if matches!(
                role.as_str(),
                "AXTextArea" | "AXTextField" | "AXSearchField" | "AXComboBox"
            ) {
                target_el = Some(cur);
                break;
            }
            if matches!(role.as_str(), "AXWindow" | "AXWebArea") {
                CFRelease(cur);
                break;
            }
            if let Some(parent) = ax_copy_attr(cur, "AXParent") {
                CFRelease(cur);
                cur = parent;
            } else {
                CFRelease(cur);
                break;
            }
        }

        let focused = target_el?;
        let in_web_area = ax_has_web_area_ancestor(focused);
        let bounds = ax_copy_rect(focused).filter(|(_, _, w, h)| *w >= 60.0 && *h >= 16.0);
        let placeholder = ax_copy_string_attr(focused, "AXPlaceholderValue").unwrap_or_default();
        let native_value = ax_copy_string_attr(focused, "AXValue").filter(|v| {
            let t = v.trim();
            !t.is_empty() && (placeholder.is_empty() || t != placeholder.trim())
        });

        CFRelease(focused);
        Some(FocusedAxInputInfo {
            bounds,
            native_value,
            in_web_area,
        })
    }
}

/// Reverse-DFS + spatial bounding-box pruned AX walk:
/// Discovers both the active composer `<textarea>` (even before click!) and all nearby toolbar buttons
/// in < 3ms without traversing long chat histories.
fn probe_composer_and_toolbar_slot(
    pid: i32,
    proc_name: &str,
    win_rect: (i32, i32, i32, i32),
) -> MacSlotCache {
    let (wx, wy, ww, wh) = win_rect;
    let is_browser = is_browser_process(proc_name);
    let mut entry = MacSlotCache {
        found_composer: false,
        slot_x: -2000,
        slot_y: -2000,
        composer_rect: None,
        has_draft: true,
        any_ax_nodes: false,
        win_rect,
        last_probed: Instant::now(),
    };

    if !ax_is_trusted(false) {
        return entry;
    }

    let min_top = if is_browser {
        (wy + 72) as f64
    } else {
        (wy + 38) as f64
    };
    let min_w = if is_browser { 220.0 } else { 180.0 };
    let max_h = ((wh as f64) * 0.92).max(200.0);

    // 1. Check actively focused text input first
    let mut chosen_composer: Option<(f64, f64, f64, f64)> = None;
    if let Some(foc) = query_focused_ax_input(pid) {
        if !is_browser || foc.in_web_area {
            if let Some((fx, fy, fw, fh)) = foc.bounds {
                let valid_box = fw >= min_w
                    && fh >= 16.0
                    && fh <= max_h
                    && fx >= (wx - 16) as f64
                    && (fx + fw) <= (wx + ww + 16) as f64
                    && fy >= min_top
                    && (fy + fh) <= (wy + wh + 16) as f64
                    && !(ww >= 640
                        && fx < (wx + 220) as f64
                        && fy < (wy + 180) as f64
                        && fw < 270.0);
                if valid_box {
                    if let Some(ref val) = foc.native_value {
                        entry.has_draft = !val.trim().is_empty();
                    }
                    chosen_composer = Some((fx, fy, fw, fh));
                }
            }
        }
    }

    // For browsers, strictly require an actively focused web input (never float over idle web pages or URL bar)
    if is_browser && chosen_composer.is_none() {
        return entry;
    }

    // 2. Walk the frontmost AXWindow (reverse child order -> hits bottom composer footer FIRST!)
    let mut widgets: Vec<(f64, f64, f64, f64, bool)> = Vec::new(); // (l, t, r, b, is_btn)
    let mut best_unfocused: Option<((f64, f64, f64, f64), i32)> = None;

    unsafe {
        let app_el = AXUIElementCreateApplication(pid);
        if !app_el.is_null() {
            ensure_manual_accessibility(pid, app_el);
            if let Some(win_el) = select_ax_window_for_bounds(app_el, win_rect) {
                let scan_min_y = if let Some((_, cy, _, _)) = chosen_composer {
                    (cy - 36.0).max((wy + 32) as f64)
                } else {
                    (wy as f64) + (wh as f64) * 0.30
                };
                let scan_max_y = (wy + wh + 24) as f64;

                // Stack items: (owned AXUIElementRef, depth)
                // Pushing children in forward order onto a LIFO stack visits the LAST child FIRST (bottom-up)!
                let mut stack: Vec<(AXUIElementRef, u16)> = vec![(win_el, 0)];
                let mut visited: usize = 0;

                while let Some((node, depth)) = stack.pop() {
                    visited += 1;
                    if visited > 2800 {
                        CFRelease(node);
                        for (rem, _) in stack.drain(..) {
                            CFRelease(rem);
                        }
                        break;
                    }

                    let role = ax_copy_string_attr(node, "AXRole").unwrap_or_default();
                    let rect_opt = ax_copy_rect(node);
                    if !role.is_empty() && depth > 0 {
                        entry.any_ax_nodes = true;
                    }

                    // Spatial pruning: skip entire subtrees that lie completely outside our vertical/horizontal scan band
                    let mut prune_subtree = false;
                    if depth >= 1 {
                        if let Some((rx, ry, rw, rh)) = rect_opt {
                            if rw > 4.0 && rh > 4.0 {
                                let out_h = (rx + rw) < (wx - 24) as f64 || rx > (wx + ww + 24) as f64;
                                let out_v = (ry + rh) < scan_min_y || ry > scan_max_y;
                                if out_h || out_v {
                                    prune_subtree = true;
                                }
                            }
                        }
                    }

                    if !prune_subtree {
                        if let Some((rx, ry, rw, rh)) = rect_opt {
                            // Collect toolbar buttons / popups + icon-sized Image/Progress indicators
                            let is_icon_indicator = matches!(
                                role.as_str(),
                                "AXImage" | "AXProgressIndicator"
                            ) && (16.0..=42.0).contains(&rw)
                                && (16.0..=40.0).contains(&rh);
                            let is_toolbar_widget = is_icon_indicator
                                || matches!(
                                    role.as_str(),
                                    "AXButton" | "AXPopUpButton" | "AXMenuButton"
                                );
                            if is_toolbar_widget
                                && (14.0..=280.0).contains(&rw)
                                && (14.0..=48.0).contains(&rh)
                                && rx >= (wx - 16) as f64
                                && (rx + rw) <= (wx + ww + 24) as f64
                                && ry >= scan_min_y - 12.0
                                && (ry + rh) <= scan_max_y
                            {
                                widgets.push((rx, ry, rx + rw, ry + rh, true));
                            }

                            // Discover primary visible chat composer when not yet clicked
                            if chosen_composer.is_none() && !is_browser {
                                let is_ta = role == "AXTextArea";
                                let is_tf = role == "AXTextField"
                                    && ry >= (wy as f64) + (wh as f64) * 0.65
                                    && rw >= 260.0;
                                if (is_ta || is_tf)
                                    && rw >= 220.0
                                    && rh >= 16.0
                                    && rh <= max_h
                                    && rx >= (wx - 16) as f64
                                    && (rx + rw) <= (wx + ww + 16) as f64
                                    && ry >= min_top
                                    && (ry + rh) <= (wy + wh + 16) as f64
                                    && !(ww >= 640
                                        && rx < (wx + 220) as f64
                                        && ry < (wy + 180) as f64
                                        && rw < 280.0)
                                    && ax_copy_bool_attr(node, "AXEnabled").unwrap_or(true)
                                {
                                    let score = (if is_ta { 20_000 } else { 0 })
                                        + ((ry + rh) as i32)
                                        + ((rw as i32) / 3);
                                    if best_unfocused.map(|(_, bs)| score > bs).unwrap_or(true) {
                                        best_unfocused = Some(((rx, ry, rw, rh), score));
                                    }
                                }
                            }
                        }

                        // Descend into container children (only treat buttons as leaves when button-sized,
                        // in case a React/Electron composer card wrapper has role="button")
                        let is_small_btn = matches!(
                            role.as_str(),
                            "AXButton" | "AXPopUpButton" | "AXMenuButton"
                        ) && rect_opt
                            .map(|(_, _, rw, rh)| rw <= 300.0 && rh <= 56.0)
                            .unwrap_or(true);
                        let is_leaf_or_list = is_small_btn
                            || matches!(
                                role.as_str(),
                                "AXStaticText"
                                    | "AXImage"
                                    | "AXTextArea"
                                    | "AXTextField"
                                    | "AXTable"
                                    | "AXOutline"
                                    | "AXMenu"
                                    | "AXMenuBar"
                            );
                        if !is_leaf_or_list && depth < 64 {
                            let children = ax_copy_children(node);
                            // Push in forward order -> LIFO stack pops LAST child first!
                            for ch in children {
                                stack.push((ch, depth + 1));
                            }
                        }
                    }

                    CFRelease(node);
                }
            }
            CFRelease(app_el);
        }
    }

    if chosen_composer.is_none() {
        chosen_composer = best_unfocused.map(|(r, _)| r);
    }

    let Some((ix, iy, iw, ih)) = chosen_composer else {
        return entry;
    };

    entry.found_composer = true;
    entry.composer_rect = Some((ix, iy, iw, ih));

    let ir_left = ix;
    let ir_top = iy;
    let ir_right = ix + iw;
    let ir_bottom = iy + ih;

    let mut inline_widgets: Vec<(f64, f64, f64, bool)> = Vec::new();
    let mut bottom_widgets: Vec<(f64, f64, f64, bool)> = Vec::new();

    for (bl, bt, br, bb, is_btn) in widgets {
        let bw = br - bl;
        let bh = bb - bt;
        if bw >= iw - 8.0 && bh >= ih - 4.0 {
            continue;
        }
        let cy = (bt + bb) * 0.5;

        let on_inline_pill = ih <= 260.0
            && (ih <= 72.0 || bl < ir_left - 4.0 || br > ir_right + 4.0)
            && bt >= ir_top - 14.0
            && bb <= ir_bottom + 18.0
            && bl >= ir_left - 64.0
            && br <= ir_right + 140.0;

        let on_bottom_band = !on_inline_pill
            && bt >= ir_bottom - 14.0
            && bt <= ir_bottom + 54.0
            && bl >= ir_left - 36.0
            && br <= ir_right + 56.0;

        if on_inline_pill {
            inline_widgets.push((bl, br, cy, is_btn));
        } else if on_bottom_band {
            bottom_widgets.push((bl, br, cy, is_btn));
        }
    }

    // Reserve right-corner send button room if a bottom toolbar exists whose rightmost button
    // (e.g. disabled `[↑]` when draft is empty in OpenCode) wasn't exposed in AX!
    let has_right_bottom_widget = bottom_widgets
        .iter()
        .any(|(_, r, _, _)| *r >= ir_right - 52.0);
    let bottom_band_right = if has_right_bottom_widget {
        ir_right + 48.0
    } else {
        ir_right - 38.0
    };

    let bottom_slot = find_best_band_slot(&bottom_widgets, ir_left - 16.0, bottom_band_right);
    let inline_slot = find_best_band_slot(&inline_widgets, ir_left - 24.0, ir_right + 140.0);

    let (sx, sy) = if bottom_widgets.len() >= 2 && bottom_slot.is_some() {
        bottom_slot.unwrap()
    } else if let Some(pos) = inline_slot {
        pos
    } else if let Some(pos) = bottom_slot {
        pos
    } else {
        let fy = if ih <= 52.0 {
            ir_top + (ih - SLOT_SIZE_PT) * 0.5
        } else {
            ir_bottom - SLOT_SIZE_PT - 6.0
        };
        (ir_right - SLOT_SIZE_PT - 6.0, fy)
    };

    entry.slot_x = sx.round() as i32;
    entry.slot_y = sy.round() as i32;
    entry
}

fn get_or_probe_slot(
    pid: i32,
    proc_name: &str,
    win_rect: (i32, i32, i32, i32),
) -> MacSlotCache {
    let cache_lock = MAC_SLOT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut prev_valid: Option<MacSlotCache> = None;
    if let Ok(guard) = cache_lock.lock() {
        if let Some(prev) = guard.get(&pid) {
            if prev.win_rect == win_rect && prev.last_probed.elapsed() < Duration::from_millis(240) {
                return prev.clone();
            }
            if prev.found_composer && prev.win_rect == win_rect && prev.last_probed.elapsed() < Duration::from_secs(3) {
                prev_valid = Some(prev.clone());
            }
        }
    }

    let mut fresh = probe_composer_and_toolbar_slot(pid, proc_name, win_rect);
    // Keep last known composer_rect across transient Electron DOM re-renders so focus recovery never drops!
    if !fresh.found_composer {
        if let Some(pv) = prev_valid {
            if fresh.composer_rect.is_none() {
                fresh.composer_rect = pv.composer_rect;
            }
        }
    }
    if let Ok(mut guard) = cache_lock.lock() {
        guard.insert(pid, fresh.clone());
    }
    fresh
}

pub fn poll_foreground_and_slot(
    store: &Arc<RuntimeStore>,
    _console_hwnd: isize,
) -> Option<ForegroundPoll> {
    static POLL_CACHE: OnceLock<Mutex<(Instant, Option<ForegroundPoll>)>> = OnceLock::new();
    let cache = POLL_CACHE.get_or_init(|| Mutex::new((Instant::now() - Duration::from_secs(5), None)));
    if let Ok(guard) = cache.lock() {
        if guard.0.elapsed() < Duration::from_millis(90) {
            return guard.1.clone();
        }
    }

    let result = query_foreground_once(store);
    if let Ok(mut guard) = cache.lock() {
        *guard = (Instant::now(), result.clone());
    }
    result
}

fn query_foreground_once(store: &Arc<RuntimeStore>) -> Option<ForegroundPoll> {
    let (pid, bundle_id, exec_name, bundle_stem, localized) = query_frontmost_app_meta()?;
    let my_pid = std::process::id() as i32;

    if pid == my_pid || bundle_id == "io.sparkin.desktop" {
        return None;
    }

    if bundle_id == "com.apple.finder"
        || exec_name.eq_ignore_ascii_case("Finder")
        || bundle_id == "com.apple.loginwindow"
    {
        set_alt_e_hotkey_enabled(false);
        return Some(ForegroundPoll {
            is_target: false,
            target_hwnd: pid as isize,
            proc_name: "Finder".into(),
            icon_x: -2000,
            icon_y: -2000,
            has_draft: false,
        });
    }

    let mut candidates: Vec<String> = Vec::new();
    for c in [&bundle_stem, &exec_name, &localized] {
        let t = c.trim();
        if !t.is_empty()
            && !t.eq_ignore_ascii_case("Electron")
            && !candidates.iter().any(|x| x.eq_ignore_ascii_case(t))
        {
            candidates.push(t.to_string());
        }
    }
    if candidates.is_empty() {
        set_alt_e_hotkey_enabled(false);
        return None;
    }

    let matched_proc = candidates.iter().find(|c| store.is_target_process(c)).cloned();
    let canonical_proc = matched_proc
        .clone()
        .unwrap_or_else(|| candidates[0].clone());

    {
        let mut rec = store.last_recent_app.write().unwrap();
        if !rec.eq_ignore_ascii_case(&canonical_proc) {
            *rec = canonical_proc.clone();
        }
    }

    if matched_proc.is_none() {
        set_alt_e_hotkey_enabled(false);
        return Some(ForegroundPoll {
            is_target: false,
            target_hwnd: pid as isize,
            proc_name: canonical_proc,
            icon_x: -2000,
            icon_y: -2000,
            has_draft: false,
        });
    }

    let Some(((wx, wy, ww, wh), win_title)) = query_front_window_for_pid(pid) else {
        set_alt_e_hotkey_enabled(false);
        return Some(ForegroundPoll {
            is_target: false,
            target_hwnd: pid as isize,
            proc_name: canonical_proc,
            icon_x: -2000,
            icon_y: -2000,
            has_draft: false,
        });
    };

    *store.last_active_target_hwnd.write().unwrap() = pid as isize;
    store.app_db.bump_activity(&canonical_proc);
    set_alt_e_hotkey_enabled(true);

    {
        let meta_lock = TARGET_META_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut map) = meta_lock.lock() {
            map.insert(pid, (canonical_proc.clone(), win_title));
        }
    }

    let (auto_snap, custom_dragged, right_off, bottom_off) = {
        let cfg = store.config.read().unwrap();
        let off = cfg
            .app_offsets
            .get(&canonical_proc.to_lowercase())
            .cloned()
            .unwrap_or_default();
        (
            cfg.auto_snap_uia,
            off.custom_dragged,
            off.right_offset as i32,
            off.bottom_offset as i32,
        )
    };

    if custom_dragged || !auto_snap {
        return Some(ForegroundPoll {
            is_target: true,
            target_hwnd: pid as isize,
            proc_name: canonical_proc,
            icon_x: wx + ww - right_off - 36,
            icon_y: wy + wh - bottom_off - 36,
            has_draft: true,
        });
    }

    let slot = get_or_probe_slot(pid, &canonical_proc, (wx, wy, ww, wh));
    if slot.found_composer {
        let in_win = slot.slot_x >= wx + 4
            && slot.slot_x + 36 <= wx + ww + 8
            && slot.slot_y >= wy + 24
            && slot.slot_y + 36 <= wy + wh + 8;
        if in_win {
            return Some(ForegroundPoll {
                is_target: true,
                target_hwnd: pid as isize,
                proc_name: canonical_proc,
                icon_x: slot.slot_x,
                icon_y: slot.slot_y,
                has_draft: slot.has_draft,
            });
        }
    }

    // Fallback ONLY for non-AX custom-canvas IM apps when Accessibility is trusted;
    // never dump the sparkle into a blind bottom-right corner on multi-pane AI IDEs or Settings tabs!
    if ax_is_trusted(false) && is_im_process_name(&canonical_proc) && !slot.any_ax_nodes {
        return Some(ForegroundPoll {
            is_target: true,
            target_hwnd: pid as isize,
            proc_name: canonical_proc,
            icon_x: wx + ww - right_off - 36,
            icon_y: wy + wh - bottom_off - 36,
            has_draft: true,
        });
    }

    Some(ForegroundPoll {
        is_target: false,
        target_hwnd: pid as isize,
        proc_name: canonical_proc,
        icon_x: -2000,
        icon_y: -2000,
        has_draft: false,
    })
}

pub fn active_foreground_app(store: &Arc<RuntimeStore>) -> (isize, String) {
    if let Some((pid, bundle_id, exec_name, bundle_stem, localized)) = query_frontmost_app_meta() {
        if pid != std::process::id() as i32 && bundle_id != "io.sparkin.desktop" {
            for c in [&bundle_stem, &exec_name, &localized] {
                if !c.trim().is_empty()
                    && !c.eq_ignore_ascii_case("Electron")
                    && store.is_target_process(c)
                {
                    return (pid as isize, c.trim().to_string());
                }
            }
            let fallback = if !bundle_stem.is_empty() {
                bundle_stem
            } else {
                localized
            };
            return (pid as isize, fallback);
        }
    }
    let recent = store.last_recent_app.read().unwrap().clone();
    let hwnd = *store.last_active_target_hwnd.read().unwrap();
    (hwnd, recent)
}

pub fn inspect_target_scene(target_hwnd: isize) -> TargetSceneInfo {
    let pid = target_hwnd as i32;
    if pid <= 0 {
        return TargetSceneInfo::default();
    }
    if let Some(lock) = TARGET_META_CACHE.get() {
        if let Ok(map) = lock.lock() {
            if let Some((proc_name, win_title)) = map.get(&pid) {
                let is_im = is_im_process_name(proc_name);
                return TargetSceneInfo {
                    app_name: proc_name.clone(),
                    is_im,
                    recipient_hint: if is_im { win_title.clone() } else { String::new() },
                };
            }
        }
    }
    TargetSceneInfo::default()
}

pub fn restore_target_focus(target_hwnd: isize) {
    let pid = target_hwnd as i32;
    if pid <= 0 || pid == std::process::id() as i32 {
        return;
    }
    let already_front = query_frontmost_app_meta()
        .map(|(fp, _, _, _, _)| fp == pid)
        .unwrap_or(false);
    if already_front {
        return;
    }

    autoreleasepool(|| unsafe {
        let running_app: *mut Object = msg_send![
            class!(NSRunningApplication),
            runningApplicationWithProcessIdentifier: pid
        ];
        if !running_app.is_null() {
            let opts: usize = 1 << 1;
            let _: BOOL = msg_send![running_app, activateWithOptions: opts];
        }
    });

    for _ in 0..28 {
        std::thread::sleep(Duration::from_millis(14));
        if query_frontmost_app_meta()
            .map(|(fp, _, _, _, _)| fp == pid)
            .unwrap_or(false)
        {
            // Give Electron / Chromium RenderWidgetHostViewCocoa time to regain key-responder focus
            std::thread::sleep(Duration::from_millis(65));
            break;
        }
    }
}

fn cached_composer_rect_for(pid: i32) -> Option<(f64, f64, f64, f64)> {
    MAC_SLOT_CACHE
        .get()
        .and_then(|l| l.lock().ok())
        .and_then(|m| m.get(&pid).and_then(|s| s.composer_rect))
}

fn rect_matches_composer(
    bounds: (f64, f64, f64, f64),
    expected: Option<(f64, f64, f64, f64)>,
) -> bool {
    let Some((cx, cy, cw, ch)) = expected else {
        return true;
    };
    let (fx, fy, fw, fh) = bounds;
    let overlap_x = fx < (cx + cw + 40.0) && (fx + fw) > (cx - 40.0);
    let overlap_y = fy < (cy + ch + 48.0) && (fy + fh) > (cy - 48.0);
    overlap_x && overlap_y
}

fn is_composer_currently_focused(pid: i32, expected: Option<(f64, f64, f64, f64)>) -> bool {
    if let Some(foc) = query_focused_ax_input(pid) {
        if let Some(b) = foc.bounds {
            return rect_matches_composer(b, expected);
        }
        return expected.is_none();
    }
    false
}

/// Locate the composer `AXUIElement` matching `composer_rect` (returns a retained `AXUIElementRef`).
unsafe fn find_composer_ax_element(
    pid: i32,
    expected: (f64, f64, f64, f64),
) -> Option<AXUIElementRef> {
    if !ax_is_trusted(false) {
        return None;
    }
    let (win_rect, _) = query_front_window_for_pid(pid)?;
    let (wx, wy, ww, wh) = win_rect;
    let (_cx, cy, _cw, _ch) = expected;

    let app_el = AXUIElementCreateApplication(pid);
    if app_el.is_null() {
        return None;
    }
    ensure_manual_accessibility(pid, app_el);
    let Some(win_el) = select_ax_window_for_bounds(app_el, win_rect) else {
        CFRelease(app_el);
        return None;
    };

    let scan_min_y = (cy - 64.0).max((wy + 24) as f64);
    let scan_max_y = (wy + wh + 24) as f64;

    let mut stack: Vec<(AXUIElementRef, u16)> = vec![(win_el, 0)];
    let mut visited: usize = 0;
    let mut found: Option<AXUIElementRef> = None;

    while let Some((node, depth)) = stack.pop() {
        visited += 1;
        if visited > 2800 {
            CFRelease(node);
            for (rem, _) in stack.drain(..) {
                CFRelease(rem);
            }
            break;
        }

        let role = ax_copy_string_attr(node, "AXRole").unwrap_or_default();
        let rect_opt = ax_copy_rect(node);

        let mut prune = false;
        if depth >= 1 {
            if let Some((rx, ry, rw, rh)) = rect_opt {
                if rw > 4.0 && rh > 4.0 {
                    let out_h = (rx + rw) < (wx - 24) as f64 || rx > (wx + ww + 24) as f64;
                    let out_v = (ry + rh) < scan_min_y || ry > scan_max_y;
                    if out_h || out_v {
                        prune = true;
                    }
                }
            }
        }

        if !prune {
            if matches!(role.as_str(), "AXTextArea" | "AXTextField" | "AXComboBox") {
                if let Some(b) = rect_opt {
                    if b.2 >= 160.0 && rect_matches_composer(b, Some(expected)) {
                        found = Some(node);
                        for (rem, _) in stack.drain(..) {
                            CFRelease(rem);
                        }
                        break;
                    }
                }
            }

            let is_small_btn = matches!(
                role.as_str(),
                "AXButton" | "AXPopUpButton" | "AXMenuButton"
            ) && rect_opt
                .map(|(_, _, rw, rh)| rw <= 300.0 && rh <= 56.0)
                .unwrap_or(true);
            let is_leaf_or_list = is_small_btn
                || matches!(
                    role.as_str(),
                    "AXStaticText"
                        | "AXImage"
                        | "AXTextArea"
                        | "AXTextField"
                        | "AXTable"
                        | "AXOutline"
                        | "AXMenu"
                        | "AXMenuBar"
                );
            if !is_leaf_or_list && depth < 64 {
                let children = ax_copy_children(node);
                for ch in children {
                    stack.push((ch, depth + 1));
                }
            }
        }

        CFRelease(node);
    }

    CFRelease(app_el);
    found
}

/// Fast, non-destructive AXValue read scoped to the target composer (works on Electron/Chromium & Cocoa!).
fn read_composer_ax_text(pid: i32) -> Option<String> {
    if !ax_is_trusted(false) {
        return None;
    }
    let expected = cached_composer_rect_for(pid);
    if let Some(foc) = query_focused_ax_input(pid) {
        let matches = foc
            .bounds
            .map(|b| rect_matches_composer(b, expected))
            .unwrap_or(expected.is_none());
        if matches {
            if let Some(val) = foc.native_value {
                if !val.trim().is_empty() {
                    return Some(val);
                }
            }
        }
    }

    if let Some(rect) = expected {
        unsafe {
            if let Some(comp_el) = find_composer_ax_element(pid, rect) {
                let placeholder =
                    ax_copy_string_attr(comp_el, "AXPlaceholderValue").unwrap_or_default();
                let val = ax_copy_string_attr(comp_el, "AXValue").filter(|v| {
                    let t = v.trim();
                    !t.is_empty() && (placeholder.is_empty() || t != placeholder.trim())
                });
                CFRelease(comp_el);
                if val.is_some() {
                    return val;
                }
            }
        }
    }
    None
}

fn post_click_inside_rect(rect: (f64, f64, f64, f64)) {
    let (cx, cy, cw, ch) = rect;
    let click_pt = CGPoint {
        x: cx + (cw * 0.18).clamp(22.0, 96.0),
        y: cy + (ch * 0.5).clamp(10.0, 22.0),
    };
    unsafe {
        let src = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_PRIVATE);
        let down = CGEventCreateMouseEvent(
            src,
            K_CG_EVENT_LEFT_MOUSE_DOWN,
            click_pt,
            K_CG_MOUSE_BUTTON_LEFT,
        );
        let up = CGEventCreateMouseEvent(
            src,
            K_CG_EVENT_LEFT_MOUSE_UP,
            click_pt,
            K_CG_MOUSE_BUTTON_LEFT,
        );
        if !down.is_null() {
            CGEventSetFlags(down, 0);
            CGEventPost(K_CG_HID_EVENT_TAP, down);
            CFRelease(down);
        }
        std::thread::sleep(Duration::from_millis(16));
        if !up.is_null() {
            CGEventSetFlags(up, 0);
            CGEventPost(K_CG_HID_EVENT_TAP, up);
            CFRelease(up);
        }
        if !src.is_null() {
            CFRelease(src);
        }
    }
}

/// Ensures the target app's composer `<textarea>` (NOT a code editor pane!) holds keyboard focus before Cmd+A/C/V.
fn ensure_composer_focused(pid: i32, force_click: bool) {
    let cached_rect = cached_composer_rect_for(pid);
    if !force_click && is_composer_currently_focused(pid, cached_rect) {
        return;
    }

    if let Some(rect) = cached_rect {
        // 1. Try clean AXFocused=true directly on the composer AXTextArea first
        if !force_click {
            unsafe {
                if let Some(comp_el) = find_composer_ax_element(pid, rect) {
                    let attr = cfstr("AXFocused");
                    let _ = AXUIElementSetAttributeValue(comp_el, attr, kCFBooleanTrue);
                    CFRelease(attr);
                    CFRelease(comp_el);
                }
            }
            std::thread::sleep(Duration::from_millis(40));
            if is_composer_currently_focused(pid, Some(rect)) {
                return;
            }
        }

        // 2. Fallback: synthesize a private-source click inside the composer box and wait for renderer focus
        post_click_inside_rect(rect);
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(18));
            if is_composer_currently_focused(pid, Some(rect)) {
                std::thread::sleep(Duration::from_millis(20));
                break;
            }
        }
    }
}

fn post_shortcut_key(keycode: u16, cmd_down: bool) {
    const VK_COMMAND: u16 = 0x37;
    unsafe {
        let src = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_PRIVATE);
        let flags = if cmd_down { K_CG_EVENT_FLAG_MASK_COMMAND } else { 0 };

        if cmd_down {
            let cmd_d = CGEventCreateKeyboardEvent(src, VK_COMMAND, true);
            if !cmd_d.is_null() {
                CGEventSetFlags(cmd_d, K_CG_EVENT_FLAG_MASK_COMMAND);
                CGEventPost(K_CG_HID_EVENT_TAP, cmd_d);
                CFRelease(cmd_d);
            }
            std::thread::sleep(Duration::from_millis(8));
        }

        let ev_down = CGEventCreateKeyboardEvent(src, keycode, true);
        let ev_up = CGEventCreateKeyboardEvent(src, keycode, false);
        if !ev_down.is_null() {
            CGEventSetFlags(ev_down, flags);
            CGEventPost(K_CG_HID_EVENT_TAP, ev_down);
            CFRelease(ev_down);
        }
        std::thread::sleep(Duration::from_millis(14));
        if !ev_up.is_null() {
            CGEventSetFlags(ev_up, flags);
            CGEventPost(K_CG_HID_EVENT_TAP, ev_up);
            CFRelease(ev_up);
        }

        if cmd_down {
            std::thread::sleep(Duration::from_millis(8));
            let cmd_u = CGEventCreateKeyboardEvent(src, VK_COMMAND, false);
            if !cmd_u.is_null() {
                CGEventSetFlags(cmd_u, 0);
                CGEventPost(K_CG_HID_EVENT_TAP, cmd_u);
                CFRelease(cmd_u);
            }
        }

        if !src.is_null() {
            CFRelease(src);
        }
    }
}

fn try_write_ax_value_direct(pid: i32, new_text: &str) -> bool {
    if !ax_is_trusted(false) {
        return false;
    }
    let expected = cached_composer_rect_for(pid);
    unsafe {
        let app_el = AXUIElementCreateApplication(pid);
        if app_el.is_null() {
            return false;
        }
        let Some(focused) = ax_copy_attr(app_el, "AXFocusedUIElement") else {
            CFRelease(app_el);
            return false;
        };
        CFRelease(app_el);

        let role = ax_copy_string_attr(focused, "AXRole").unwrap_or_default();
        let is_text = matches!(role.as_str(), "AXTextArea" | "AXTextField");
        let in_composer = ax_copy_rect(focused)
            .map(|b| rect_matches_composer(b, expected))
            .unwrap_or(expected.is_none());
        if !is_text || !in_composer || ax_has_web_area_ancestor(focused) {
            CFRelease(focused);
            return false;
        }

        let attr_val = cfstr("AXValue");
        let cf_new = cfstr(new_text);
        let set_err = AXUIElementSetAttributeValue(focused, attr_val, cf_new);
        CFRelease(cf_new);
        CFRelease(attr_val);

        let verified = if set_err == 0 {
            ax_copy_string_attr(focused, "AXValue")
                .map(|rb| rb == new_text)
                .unwrap_or(false)
        } else {
            false
        };

        CFRelease(focused);
        verified
    }
}

fn log_accessibility_missing() {
    if let Some(sh) = MAC_HANDLES.get() {
        sh.store.push_log(RunLogEntry {
            time: String::new(),
            ok: false,
            channel: "macos-ax".into(),
            template_id: String::new(),
            ms: 0,
            in_chars: 0,
            out_chars: 0,
            error: "需在「系统设置 → 隐私与安全性 → 辅助功能」勾选 SparkIn".into(),
        });
        let _ = sh.app.emit("store-updated", ());
    }
}

pub fn capture_draft_from_target(target_hwnd: isize) -> Result<String, String> {
    let pid = target_hwnd as i32;
    if pid <= 0 {
        return Err("未检测到目标窗口".into());
    }

    if !ax_is_trusted(true) {
        log_accessibility_missing();
        return Err("请在 macOS「系统设置 → 隐私与安全性 → 辅助功能」中允许 SparkIn".into());
    }

    // 1. Fast non-destructive AXValue read directly from the composer (works instantly on Antigravity / Electron & Cocoa!)
    if let Some(ax_text) = read_composer_ax_text(pid) {
        restore_target_focus(target_hwnd);
        return Ok(ax_text);
    }

    restore_target_focus(target_hwnd);
    ensure_composer_focused(pid, false);

    if let Some(ax_text) = read_composer_ax_text(pid) {
        return Ok(ax_text);
    }

    // 2. Clipboard copy fallback with pasteboard polling & 1 automatic retry for custom non-AX editors
    let prev = read_pbpaste();
    for attempt in 0..2 {
        let _ = write_pbcopy("__SI_EMPTY__");
        if attempt == 1 {
            ensure_composer_focused(pid, true);
        }
        post_shortcut_key(VK_ANSI_A, true);
        std::thread::sleep(Duration::from_millis(55));
        post_shortcut_key(VK_ANSI_C, true);

        let mut cur = String::from("__SI_EMPTY__");
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(26));
            let polled = read_pbpaste();
            if polled != "__SI_EMPTY__" && !polled.trim().is_empty() {
                cur = polled;
                break;
            }
        }
        post_shortcut_key(VK_RIGHT_ARROW, false);

        if cur != "__SI_EMPTY__" && !cur.trim().is_empty() {
            let _ = write_pbcopy(&prev);
            return Ok(cur);
        }
    }

    let _ = write_pbcopy(&prev);
    Err("输入框为空".into())
}

pub fn write_text_in_place(target_hwnd: isize, new_text: &str) -> Result<(), String> {
    let pid = target_hwnd as i32;
    if pid <= 0 {
        return Err("未检测到目标窗口".into());
    }

    if !ax_is_trusted(true) {
        log_accessibility_missing();
        return Err("请在 macOS「系统设置 → 隐私与安全性 → 辅助功能」中允许 SparkIn".into());
    }

    restore_target_focus(target_hwnd);
    ensure_composer_focused(pid, false);

    if try_write_ax_value_direct(pid, new_text) {
        return Ok(());
    }

    let prev = read_pbpaste();
    write_pbcopy(new_text)?;

    for attempt in 0..2 {
        if attempt == 1 {
            restore_target_focus(target_hwnd);
            ensure_composer_focused(pid, true);
        }
        post_shortcut_key(VK_ANSI_A, true);
        std::thread::sleep(Duration::from_millis(60));
        post_shortcut_key(VK_ANSI_V, true);
        std::thread::sleep(Duration::from_millis(115));

        // Verify via AXValue readback on Electron/Chromium composer; retry once if paste was dropped!
        if let Some(after) = read_composer_ax_text(pid) {
            if after.trim() == new_text.trim() {
                break;
            }
        } else {
            break;
        }
    }

    let prev_owned = prev;
    if !prev_owned.is_empty() {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(950));
            let _ = write_pbcopy(&prev_owned);
        });
    }
    Ok(())
}

pub fn read_current_input_fast(target_hwnd: isize) -> Option<String> {
    let pid = target_hwnd as i32;
    if pid <= 0 {
        return None;
    }
    read_composer_ax_text(pid)
}

unsafe fn nsstring_from_str(s: &str) -> *mut Object {
    const NS_UTF8_STRING_ENCODING: usize = 4;
    let alloc: *mut Object = msg_send![class!(NSString), alloc];
    if alloc.is_null() {
        return std::ptr::null_mut();
    }
    let ns: *mut Object = msg_send![
        alloc,
        initWithBytes: s.as_ptr() as *const c_void
        length: s.len()
        encoding: NS_UTF8_STRING_ENCODING
    ];
    if ns.is_null() {
        return std::ptr::null_mut();
    }
    msg_send![ns, autorelease]
}

/// Native Objective-C NSPasteboard UTF-8 reader (immune to LaunchServices GUI empty `LANG` locale!).
fn read_pbpaste() -> String {
    autoreleasepool(|| unsafe {
        let pb: *mut Object = msg_send![class!(NSPasteboard), generalPasteboard];
        if pb.is_null() {
            return String::new();
        }
        let utf8_type = nsstring_from_str("public.utf8-plain-text");
        if utf8_type.is_null() {
            return String::new();
        }
        let ns_val: *mut Object = msg_send![pb, stringForType: utf8_type];
        nsstring_to_string(ns_val)
    })
}

/// Native Objective-C NSPasteboard UTF-8 writer (immune to LaunchServices GUI `pbcopy` C-locale truncation!).
fn write_pbcopy(s: &str) -> Result<(), String> {
    autoreleasepool(|| unsafe {
        let pb: *mut Object = msg_send![class!(NSPasteboard), generalPasteboard];
        if pb.is_null() {
            return Err("无法访问系统剪贴板".into());
        }
        let _: isize = msg_send![pb, clearContents];
        let ns_str = nsstring_from_str(s);
        let utf8_type = nsstring_from_str("public.utf8-plain-text");
        if ns_str.is_null() || utf8_type.is_null() {
            return Err("构造 UTF-8 剪贴板文本失败".into());
        }
        let ok: BOOL = msg_send![pb, setString: ns_str forType: utf8_type];
        if ok == NO {
            return Err("写入系统剪贴板失败".into());
        }
        Ok(())
    })
}

fn plist_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join("Library/LaunchAgents/io.sparkin.desktop.plist")
}

pub fn is_startup_enabled(_root_dir: &Path) -> bool {
    plist_path().exists()
}

pub fn set_startup_enabled(_root_dir: &Path, enable: bool) -> Result<(), String> {
    let p = plist_path();
    if !enable {
        let _ = fs::remove_file(p);
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>io.sparkin.desktop</string>\n  <key>ProgramArguments</key><array><string>{}</string><string>--silent</string></array>\n  <key>RunAtLoad</key><true/>\n</dict>\n</plist>\n",
        exe.display()
    );
    fs::write(p, xml).map_err(|e| e.to_string())
}
