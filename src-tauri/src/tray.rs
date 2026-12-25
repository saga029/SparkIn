// Cross-Platform Tray Icon + Feishu-Style Modern Frameless Popover Menu Controller

use crate::config::{RuntimeStore, TrayBadgeState};
use std::sync::Arc;
use tauri::image::Image;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

pub const TRAY_ID: &str = "sparkin-main-tray";

pub fn render_tray_rgba_icon(state: TrayBadgeState) -> Image<'static> {
    // Transparent-background dual concave purple sparkle icon at native OS tray pixel size (SM_CXSMICON)
    // Both stars are aligned on exact physical pixel centers ((6.5, 6.5) & (12.5, 12.5) at 16x16) with 8x8 supersampling.
    let sz: usize = crate::platform::system_tray_icon_size();
    let mut buf = vec![0u8; sz * sz * 4];

    let (c1, c2): ([f32; 3], [f32; 3]) = match state {
        TrayBadgeState::Paused => ([148.0, 163.0, 184.0], [100.0, 116.0, 139.0]),
        TrayBadgeState::Running => ([56.0, 189.0, 248.0], [99.0, 102.0, 241.0]),
        _ => ([139.0, 92.0, 246.0], [109.0, 40.0, 217.0]), // #8B5CF6 -> #6D28D9
    };

    let k = (sz as f32) / 16.0;
    // Snap star centers to exact pixel centers (.5) so all 4 tips of both stars stay razor-sharp at 16x16!
    let c1x = (6.0 * k).floor() + 0.5;
    let c1y = (6.0 * k).floor() + 0.5;
    let r1 = 6.1 * k;

    let c2x = (12.0 * k).floor() + 0.5;
    let c2y = (12.0 * k).floor() + 0.5;
    let r2 = 3.15 * k;

    let badge_cx = 13.0 * k;
    let badge_cy = 3.0 * k;
    let badge_outer_sq = (2.6 * k).powi(2);
    let badge_inner_sq = (1.8 * k).powi(2);

    for py in 0..sz {
        for px in 0..sz {
            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_a = 0.0f32;

            for sy in 0..8 {
                for sx in 0..8 {
                    let fx = px as f32 + (sx as f32 + 0.5) * 0.125;
                    let fy = py as f32 + (sy as f32 + 0.5) * 0.125;

                    let mut pr = 0.0f32;
                    let mut pg = 0.0f32;
                    let mut pb = 0.0f32;
                    let mut pa = 0.0f32;

                    // Quadratic Bezier concave 4-point star test: (|dx|/R)^0.56 + (|dy|/R)^0.56 <= 1.0
                    let ax1 = (fx - c1x).abs() / r1;
                    let ay1 = (fy - c1y).abs() / r1;
                    let in_big = ax1 <= 1.0 && ay1 <= 1.0 && (ax1.powf(0.56) + ay1.powf(0.56) <= 1.0);

                    let ax2 = (fx - c2x).abs() / r2;
                    let ay2 = (fy - c2y).abs() / r2;
                    let in_small = !in_big
                        && ax2 <= 1.0
                        && ay2 <= 1.0
                        && (ax2.powf(0.58) + ay2.powf(0.58) <= 1.0);

                    if in_big || in_small {
                        let t = ((fx + fy) / ((sz as f32) * 1.8)).clamp(0.0, 1.0);
                        pr = c1[0] * (1.0 - t) + c2[0] * t;
                        pg = c1[1] * (1.0 - t) + c2[1] * t;
                        pb = c1[2] * (1.0 - t) + c2[2] * t;
                        pa = 1.0;
                    }

                    if state == TrayBadgeState::Warning || state == TrayBadgeState::Offline {
                        let bdx = fx - badge_cx;
                        let bdy = fy - badge_cy;
                        let bdist_sq = bdx * bdx + bdy * bdy;
                        if bdist_sq <= badge_outer_sq {
                            pa = 1.0;
                            if bdist_sq <= badge_inner_sq {
                                if state == TrayBadgeState::Warning {
                                    pr = 245.0;
                                    pg = 158.0;
                                    pb = 11.0;
                                } else {
                                    pr = 239.0;
                                    pg = 68.0;
                                    pb = 68.0;
                                }
                            } else {
                                pr = 255.0;
                                pg = 255.0;
                                pb = 255.0;
                            }
                        }
                    }

                    sum_r += pr * pa;
                    sum_g += pg * pa;
                    sum_b += pb * pa;
                    sum_a += pa;
                }
            }

            if sum_a > 0.0 {
                let idx = (py * sz + px) * 4;
                buf[idx] = (sum_r / sum_a).round().clamp(0.0, 255.0) as u8;
                buf[idx + 1] = (sum_g / sum_a).round().clamp(0.0, 255.0) as u8;
                buf[idx + 2] = (sum_b / sum_a).round().clamp(0.0, 255.0) as u8;
                buf[idx + 3] = ((sum_a / 64.0) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    Image::new_owned(buf, sz as u32, sz as u32)
}

pub fn show_tray_popover(app: &AppHandle, store: &Arc<RuntimeStore>, click_x: i32, click_y: i32) {
    let ah = app.clone();
    let st = store.clone();
    // Capture the active foreground app right as the user right-clicks the system tray icon
    let (fg_hwnd, fg_proc) = crate::platform::active_foreground_app(&store);

    let _ = app.run_on_main_thread(move || {
        let Some(win) = ah.get_webview_window("tray_menu") else {
            return;
        };
        let startup = crate::platform::is_startup_enabled(&st.root_dir);
        let mut snap = st.snapshot(startup);

        if !fg_proc.is_empty() && st.is_target_process(&fg_proc) {
            let mut ctx = st.resolve_style_for_proc(&fg_proc);
            ctx.is_inline = true; // indicates a valid foreground target app is active!
            ctx.target_hwnd = fg_hwnd;
            snap.menu_context = ctx;
        }

        let sf = win.scale_factor().unwrap_or(1.0);
        let pw = (212.0 * sf).round() as i32;
        let ph = (384.0 * sf).round() as i32;

        let (wl, wt, wr, wb) = if cfg!(target_os = "windows") {
            crate::platform::work_area_bounds()
        } else if let Ok(Some(mon)) = win.current_monitor().or_else(|_| win.primary_monitor()) {
            let pos = mon.position();
            let sz = mon.size();
            (
                pos.x,
                pos.y,
                pos.x + sz.width as i32,
                pos.y + sz.height as i32,
            )
        } else {
            crate::platform::work_area_bounds()
        };
        let top_bar_anchor = click_y <= wt + (72.0 * sf).round() as i32;
        if top_bar_anchor {
            snap.menu_context.open_below = true;
        }
        let _ = win.emit("tray-sync", &snap);

        let x = (click_x - pw / 2).clamp(wl + 4, (wr - pw - 4).max(wl + 4));
        let y = if top_bar_anchor {
            (wt + (26.0 * sf).round() as i32).max(click_y)
        } else if click_y >= wb - 36 {
            wb - ph
        } else {
            (click_y - ph).clamp(wt + 4, (wb - ph - 4).max(wt + 4))
        };

        let _ = win.set_position(PhysicalPosition::new(x, y));
        let _ = win.show();
        let _ = win.set_focus();
        crate::platform::focus_popup_window(&win);
    });
}

pub fn hide_tray_popover(app: &AppHandle) {
    let ah = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = ah.get_webview_window("tray_menu") {
            let _ = win.hide();
        }
    });
}

#[allow(deprecated)]
pub fn init_system_tray(app: &AppHandle, store: Arc<RuntimeStore>) -> tauri::Result<()> {
    let init_state = store.compute_tray_state();
    let icon = render_tray_rgba_icon(init_state);
    let store_click = store.clone();

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .icon_as_template(false)
        .tooltip("SparkIn 星嵌")
        .show_menu_on_left_click(false)
        .on_tray_icon_event(move |tray, event| {
            let app_handle = tray.app_handle();
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => {
                    hide_tray_popover(app_handle);
                    let _ = app_handle.emit("open-console", 0i32);
                }
                TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } => {
                    show_tray_popover(
                        app_handle,
                        &store_click,
                        position.x as i32,
                        position.y as i32,
                    );
                }
                TrayIconEvent::Click {
                    button: MouseButton::Middle,
                    button_state: MouseButtonState::Up,
                    ..
                } => {
                    hide_tray_popover(app_handle);
                    {
                        let mut cfg = store_click.config.write().unwrap();
                        cfg.icon_only_visible = !cfg.icon_only_visible;
                    }
                    store_click.save_config();
                    refresh_tray(app_handle, &store_click);
                    let _ = app_handle.emit("store-updated", ());
                }
                _ => {}
            }
        })
        .build(app)?;

    crate::platform::promote_tray_icon_if_supported();
    Ok(())
}

#[allow(deprecated)]
pub fn refresh_tray(app: &AppHandle, store: &Arc<RuntimeStore>) {
    let ah = app.clone();
    let st_arc = store.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = ah.tray_by_id(TRAY_ID) {
            let st = st_arc.compute_tray_state();
            let _ = tray.set_icon(Some(render_tray_rgba_icon(st)));
            let _ = tray.set_icon_as_template(false);
            let tip = match st {
                TrayBadgeState::Running => "SparkIn · 润色中",
                TrayBadgeState::Paused => "SparkIn · 图标已隐藏",
                TrayBadgeState::Offline => "SparkIn · 未就绪",
                TrayBadgeState::Warning => "SparkIn · 热备运行",
                TrayBadgeState::Ready => "SparkIn 星嵌",
            };
            let _ = tray.set_tooltip(Some(tip));
        }
    });
}
