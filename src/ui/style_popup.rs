use std::sync::Once;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, InvalidateRect, ScreenToClient, SelectObject, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, GetWindowLongPtrW,
    LoadCursorW, RegisterClassExW, SetCursor, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, CS_DROPSHADOW, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CREATE,
    WM_DESTROY, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_SETCURSOR, WNDCLASSEXW, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::model::{is_dark_color, COLOR_PRESETS};
use crate::state;
use crate::ui::gfx::{argb, Canvas, IconKind};
use crate::ui::{self, dialogs, manager, sticky};

const POPUP_CLASS: PCWSTR = w!("MiniNoteStylePopupClass");
static REGISTER: Once = Once::new();

struct StylePopupData {
    note_id: String,
    owner_sticky: HWND,
    dpi: u32,
    current_color: u32,
    current_opacity_pct: i32,
    current_font_size: u16,
    current_font_family: String,
    hover_swatch: Option<usize>,
    hover_custom: bool,
    hover_slider: bool,
    dragging_slider: bool,
    hover_font_dec: bool,
    hover_font_inc: bool,
    hover_font_btn: bool,
    picking_modal: bool,
}

impl StylePopupData {
    fn swatch_center(&self, idx: usize) -> (f32, f32, f32) {
        let d = self.dpi;
        let col = (idx % 6) as i32;
        let row = (idx / 6) as i32;
        let start_x = ui::scale_px(30, d) as f32;
        let start_y = ui::scale_px(54, d) as f32;
        let step_x = ui::scale_px(38, d) as f32;
        let step_y = ui::scale_px(38, d) as f32;
        let r = ui::scale_px(14, d) as f32;
        (start_x + col as f32 * step_x, start_y + row as f32 * step_y, r)
    }

    fn hit_swatch(&self, x: i32, y: i32) -> Option<usize> {
        for idx in 0..COLOR_PRESETS.len() {
            let (cx, cy, r) = self.swatch_center(idx);
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            if dx * dx + dy * dy <= (r + 3.0) * (r + 3.0) {
                return Some(idx);
            }
        }
        None
    }

    fn custom_btn_rect(&self) -> RECT {
        let d = self.dpi;
        RECT {
            left: ui::scale_px(16, d),
            top: ui::scale_px(116, d),
            right: ui::scale_px(236, d),
            bottom: ui::scale_px(146, d),
        }
    }

    fn slider_track_rect(&self) -> RECT {
        let d = self.dpi;
        RECT {
            left: ui::scale_px(22, d),
            top: ui::scale_px(184, d),
            right: ui::scale_px(230, d),
            bottom: ui::scale_px(208, d),
        }
    }

    fn pct_from_x(&self, x: i32) -> i32 {
        let tr = self.slider_track_rect();
        let w = (tr.right - tr.left).max(1) as f32;
        let t = ((x - tr.left) as f32 / w).clamp(0.0, 1.0);
        (30.0 + t * 70.0).round() as i32
    }

    fn font_segment_rect(&self) -> RECT {
        let d = self.dpi;
        RECT {
            left: ui::scale_px(114, d),
            top: ui::scale_px(224, d),
            right: ui::scale_px(236, d),
            bottom: ui::scale_px(252, d),
        }
    }

    fn font_dec_rect(&self) -> RECT {
        let s = self.font_segment_rect();
        let w = (s.right - s.left) / 3;
        RECT {
            left: s.left,
            top: s.top,
            right: s.left + w,
            bottom: s.bottom,
        }
    }

    fn font_inc_rect(&self) -> RECT {
        let s = self.font_segment_rect();
        let w = (s.right - s.left) / 3;
        RECT {
            left: s.right - w,
            top: s.top,
            right: s.right,
            bottom: s.bottom,
        }
    }

    fn font_family_btn_rect(&self) -> RECT {
        let d = self.dpi;
        RECT {
            left: ui::scale_px(88, d),
            top: ui::scale_px(264, d),
            right: ui::scale_px(236, d),
            bottom: ui::scale_px(294, d),
        }
    }
}

fn pt_in_rect(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub fn close_active_popup() {
    let existing = state::with_app_mut(|a| a.style_popup_hwnd.take());
    if let Some(h) = existing {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

pub fn open_style_popup(note_id: &str, owner_sticky: HWND, anchor_x: i32, anchor_y: i32) {
    close_active_popup();

    let Some((color, opacity, font_size, font_family)) = state::with_app(|a| {
        let def_font = &a.vault.settings.default_font_family;
        a.find_note(note_id).map(|n| {
            (
                n.color,
                n.opacity,
                n.font_size,
                n.resolved_font_family(def_font).to_string(),
            )
        })
    }) else {
        return;
    };

    unsafe {
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(_) => return,
        };
        REGISTER.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(popup_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: POPUP_CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        });

        let dpi = ui::window_dpi(owner_sticky);
        let w = ui::scale_px(252, dpi);
        let h = ui::scale_px(310, dpi);
        let wa = ui::workarea_for_point(anchor_x, anchor_y);
        let x = anchor_x.clamp(wa.left + 4, (wa.right - w - 4).max(wa.left));
        let y = if anchor_y + h > wa.bottom - 4 {
            (anchor_y - h - 38).max(wa.top + 4)
        } else {
            anchor_y
        };

        let opacity_pct = ((opacity as f32 / 255.0) * 100.0)
            .round()
            .clamp(30.0, 100.0) as i32;
        let data = Box::new(StylePopupData {
            note_id: note_id.to_string(),
            owner_sticky,
            dpi,
            current_color: color,
            current_opacity_pct: opacity_pct,
            current_font_size: font_size,
            current_font_family: font_family,
            hover_swatch: None,
            hover_custom: false,
            hover_slider: false,
            dragging_slider: false,
            hover_font_dec: false,
            hover_font_inc: false,
            hover_font_btn: false,
            picking_modal: false,
        });
        let raw = Box::into_raw(data);

        let hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            POPUP_CLASS,
            w!("样式设置"),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            w,
            h,
            owner_sticky,
            None,
            hinst,
            Some(raw as *const _),
        ) {
            Ok(hw) => hw,
            Err(_) => {
                drop(Box::from_raw(raw));
                return;
            }
        };

        let th = ui::theme_colors(ui::is_dark_mode());
        ui::enable_rounded_corners(hwnd);
        ui::set_dwm_border_color(hwnd, th.popup_border);
        state::with_app_mut(|a| {
            a.style_popup_hwnd = Some(hwnd);
        });
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    }
}

unsafe fn get_data(hwnd: HWND) -> Option<&'static mut StylePopupData> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut StylePopupData;
    if ptr.is_null() {
        None
    } else {
        Some(&mut *ptr)
    }
}

fn apply_color(data: &mut StylePopupData, rgb: u32, hwnd: HWND) {
    data.current_color = rgb;
    let nid = data.note_id.clone();
    state::with_app_mut(|a| {
        if let Some(n) = a.find_note_mut(&nid) {
            n.color = rgb;
            n.updated_at = chrono::Local::now().timestamp();
            a.dirty = true;
        }
    });
    sticky::refresh_sticky(&nid);
    manager::refresh_manager();
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

fn apply_opacity(data: &mut StylePopupData, pct: i32, hwnd: HWND) {
    let pct = pct.clamp(30, 100);
    if data.current_opacity_pct == pct {
        return;
    }
    data.current_opacity_pct = pct;
    let alpha = ((pct as f32 / 100.0) * 255.0).round().clamp(77.0, 255.0) as u8;
    let nid = data.note_id.clone();
    state::with_app_mut(|a| {
        if let Some(n) = a.find_note_mut(&nid) {
            n.opacity = alpha;
            a.dirty = true;
        }
    });
    sticky::apply_sticky_opacity(data.owner_sticky, alpha);
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

fn apply_font_size(data: &mut StylePopupData, new_size: u16, hwnd: HWND) {
    let clamped = new_size.clamp(8, 36);
    data.current_font_size = clamped;
    let nid = data.note_id.clone();
    state::with_app_mut(|a| {
        if let Some(n) = a.find_note_mut(&nid) {
            n.font_size = clamped;
            a.dirty = true;
        }
    });
    sticky::refresh_sticky(&nid);
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

fn apply_font_family(data: &mut StylePopupData, font_name: String, hwnd: HWND) {
    data.current_font_family = font_name.clone();
    let nid = data.note_id.clone();
    state::with_app_mut(|a| {
        if let Some(n) = a.find_note_mut(&nid) {
            n.font_family = Some(font_name);
            n.updated_at = chrono::Local::now().timestamp();
            a.dirty = true;
        }
    });
    sticky::refresh_sticky(&nid);
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;

            if w > 0 && h > 0 {
                let mem = CreateCompatibleDC(hdc);
                let bmp = CreateCompatibleBitmap(hdc, w, h);
                let old = SelectObject(mem, HGDIOBJ(bmp.0));

                let th = ui::theme_colors(ui::is_dark_mode());
                ui::fill_solid_rect(mem, rc, th.popup_bg);

                if let Some(data) = get_data(hwnd) {
                    let d = data.dpi;
                    let font_label = ui::create_ui_font_semibold(9, d);
                    let font_small = ui::create_ui_font(8, d, false);

                    if let Some(cv) = Canvas::from_hdc(mem) {
                        cv.fill_rect(0.0, 0.0, w as f32, h as f32, argb(255, th.popup_bg));

                        // Circular 12 Color Swatches
                        for (idx, preset) in COLOR_PRESETS.iter().enumerate() {
                            let (cx, cy, r) = data.swatch_center(idx);
                            let selected = data.current_color == preset.rgb;
                            let hovered = data.hover_swatch == Some(idx);

                            if selected {
                                cv.stroke_circle(cx, cy, r + 3.0, argb(255, 0x3B82F6), 2.0);
                            } else if hovered {
                                cv.stroke_circle(cx, cy, r + 2.5, argb(160, 0x94A3B8), 1.5);
                            }

                            cv.fill_circle(cx, cy, r, argb(255, preset.rgb));
                            cv.stroke_circle(
                                cx,
                                cy,
                                r,
                                if th.dark { argb(80, 0xFFFFFF) } else { argb(42, 0x0F172A) },
                                1.0,
                            );

                            if selected {
                                let ck = if is_dark_color(preset.rgb) {
                                    argb(255, 0xFFFFFF)
                                } else {
                                    argb(230, 0x0F172A)
                                };
                                let ck_rc = RECT {
                                    left: (cx - r) as i32,
                                    top: (cy - r) as i32,
                                    right: (cx + r) as i32,
                                    bottom: (cy + r) as i32,
                                };
                                cv.draw_icon(IconKind::Check, ck_rc, ck, (d as f32 * 0.9) as u32);
                            }
                        }

                        // Custom Color Button
                        let cbr = data.custom_btn_rect();
                        cv.fill_round_rect(
                            cbr,
                            8.0,
                            argb(255, if data.hover_custom { th.btn_sec_hover } else { th.seg_bg }),
                        );
                        cv.stroke_round_rect(
                            cbr,
                            8.0,
                            argb(255, if data.hover_custom { 0x3B82F6 } else { th.border }),
                            1.1,
                        );
                        let pal_rc = RECT {
                            left: cbr.left + ui::scale_px(44, d),
                            top: cbr.top,
                            right: cbr.left + ui::scale_px(68, d),
                            bottom: cbr.bottom,
                        };
                        cv.draw_icon(
                            IconKind::Palette {
                                swatch_rgb: data.current_color,
                            },
                            pal_rc,
                            argb(210, th.text_muted),
                            (d as f32 * 0.85) as u32,
                        );

                        // Subtle divider
                        cv.fill_rect(
                            ui::scale_px(16, d) as f32,
                            ui::scale_px(156, d) as f32,
                            (w - ui::scale_px(32, d)) as f32,
                            1.0,
                            argb(255, th.divider),
                        );

                        // Custom Smooth Anti-Aliased Opacity Slider
                        let tr = data.slider_track_rect();
                        let track_cy = (tr.top + tr.bottom) as f32 * 0.5;
                        let track_h = ui::scale_px(6, d).max(5);
                        let bar_rc = RECT {
                            left: tr.left,
                            top: (track_cy - track_h as f32 * 0.5).round() as i32,
                            right: tr.right,
                            bottom: (track_cy + track_h as f32 * 0.5).round() as i32,
                        };
                        cv.fill_round_rect(bar_rc, track_h as f32 * 0.5, argb(255, th.track_bg));

                        let t = ((data.current_opacity_pct - 30) as f32 / 70.0).clamp(0.0, 1.0);
                        let thumb_x = tr.left as f32 + t * (tr.right - tr.left) as f32;
                        let fill_rc = RECT {
                            left: bar_rc.left,
                            top: bar_rc.top,
                            right: thumb_x.round() as i32,
                            bottom: bar_rc.bottom,
                        };
                        cv.fill_round_rect_gradient_h(
                            fill_rc,
                            track_h as f32 * 0.5,
                            argb(255, 0x60A5FA),
                            argb(255, 0x2563EB),
                        );

                        let thumb_r = if data.dragging_slider || data.hover_slider {
                            ui::scale_px(9, d) as f32
                        } else {
                            ui::scale_px(8, d) as f32
                        };
                        cv.fill_circle(thumb_x, track_cy + 1.0, thumb_r + 1.5, argb(40, 0x000000));
                        cv.fill_circle(thumb_x, track_cy, thumb_r, argb(255, 0xFFFFFF));
                        cv.stroke_circle(thumb_x, track_cy, thumb_r, argb(255, 0x3B82F6), 2.2);

                        // Font Size Segmented Pill
                        let seg = data.font_segment_rect();
                        cv.fill_round_rect(seg, 8.0, argb(255, th.seg_bg));
                        cv.stroke_round_rect(seg, 8.0, argb(255, th.border), 1.0);
                        let fdec = data.font_dec_rect();
                        let finc = data.font_inc_rect();
                        if data.hover_font_dec {
                            cv.fill_round_rect(fdec, 7.0, argb(255, th.seg_hover));
                        }
                        if data.hover_font_inc {
                            cv.fill_round_rect(finc, 7.0, argb(255, th.seg_hover));
                        }

                        // Font Family Selector Pill
                        let ff = data.font_family_btn_rect();
                        cv.fill_round_rect(
                            ff,
                            8.0,
                            argb(255, if data.hover_font_btn { th.seg_hover } else { th.seg_bg }),
                        );
                        cv.stroke_round_rect(
                            ff,
                            8.0,
                            argb(255, if data.hover_font_btn { 0x3B82F6 } else { th.border }),
                            1.0,
                        );
                    }

                    // Text labels
                    let color_name = data
                        .hover_swatch
                        .and_then(|i| COLOR_PRESETS.get(i).map(|p| p.name))
                        .or_else(|| {
                            COLOR_PRESETS
                                .iter()
                                .find(|p| p.rgb == data.current_color)
                                .map(|p| p.name)
                        })
                        .unwrap_or("自定义");

                    ui::draw_text_styled(
                        mem,
                        "便签配色",
                        RECT {
                            left: ui::scale_px(16, d),
                            top: ui::scale_px(12, d),
                            right: ui::scale_px(120, d),
                            bottom: ui::scale_px(32, d),
                        },
                        th.text,
                        font_label,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                    ui::draw_text_styled(
                        mem,
                        color_name,
                        RECT {
                            left: ui::scale_px(120, d),
                            top: ui::scale_px(12, d),
                            right: w - ui::scale_px(16, d),
                            bottom: ui::scale_px(32, d),
                        },
                        th.text_muted,
                        font_small,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                    );

                    let cbr = data.custom_btn_rect();
                    ui::draw_text_styled(
                        mem,
                        "自定义颜色...",
                        RECT {
                            left: cbr.left + ui::scale_px(22, d),
                            top: cbr.top,
                            right: cbr.right,
                            bottom: cbr.bottom,
                        },
                        th.text_sec,
                        font_small,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );

                    ui::draw_text_styled(
                        mem,
                        "窗口透明度",
                        RECT {
                            left: ui::scale_px(16, d),
                            top: ui::scale_px(164, d),
                            right: ui::scale_px(140, d),
                            bottom: ui::scale_px(184, d),
                        },
                        th.text,
                        font_label,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                    ui::draw_text_styled(
                        mem,
                        &format!("{}%", data.current_opacity_pct),
                        RECT {
                            left: ui::scale_px(140, d),
                            top: ui::scale_px(164, d),
                            right: w - ui::scale_px(16, d),
                            bottom: ui::scale_px(184, d),
                        },
                        if th.dark { 0x60A5FA } else { 0x2563EB },
                        font_label,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                    );

                    let seg = data.font_segment_rect();
                    ui::draw_text_styled(
                        mem,
                        "正文字号",
                        RECT {
                            left: ui::scale_px(16, d),
                            top: seg.top,
                            right: ui::scale_px(110, d),
                            bottom: seg.bottom,
                        },
                        th.text,
                        font_label,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                    let fdec = data.font_dec_rect();
                    let finc = data.font_inc_rect();
                    ui::draw_text_styled(
                        mem,
                        "A-",
                        fdec,
                        th.text_sec,
                        font_label,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    ui::draw_text_styled(
                        mem,
                        &format!("{}", data.current_font_size),
                        RECT {
                            left: fdec.right,
                            top: seg.top,
                            right: finc.left,
                            bottom: seg.bottom,
                        },
                        th.text,
                        font_label,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    ui::draw_text_styled(
                        mem,
                        "A+",
                        finc,
                        th.text_sec,
                        font_label,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );

                    let ff = data.font_family_btn_rect();
                    ui::draw_text_styled(
                        mem,
                        "正文字体",
                        RECT {
                            left: ui::scale_px(16, d),
                            top: ff.top,
                            right: ui::scale_px(84, d),
                            bottom: ff.bottom,
                        },
                        th.text,
                        font_label,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                    ui::draw_text_styled(
                        mem,
                        &data.current_font_family,
                        RECT {
                            left: ff.left + ui::scale_px(10, d),
                            top: ff.top,
                            right: ff.right - ui::scale_px(20, d),
                            bottom: ff.bottom,
                        },
                        th.text_sec,
                        font_small,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    ui::draw_text_styled(
                        mem,
                        "▾",
                        RECT {
                            left: ff.right - ui::scale_px(20, d),
                            top: ff.top,
                            right: ff.right - ui::scale_px(6, d),
                            bottom: ff.bottom,
                        },
                        th.text_muted,
                        font_small,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );

                    let _ = DeleteObject(font_label);
                    let _ = DeleteObject(font_small);
                }

                let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old);
                let _ = DeleteObject(bmp);
                let _ = DeleteDC(mem);
            }

            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if let Some(data) = get_data(hwnd) {
                if data.dragging_slider {
                    let pct = data.pct_from_x(x);
                    apply_opacity(data, pct, hwnd);
                    return LRESULT(0);
                }
                let new_swatch = data.hit_swatch(x, y);
                let new_custom = pt_in_rect(data.custom_btn_rect(), x, y);
                let new_slider = pt_in_rect(data.slider_track_rect(), x, y);
                let new_dec = pt_in_rect(data.font_dec_rect(), x, y);
                let new_inc = pt_in_rect(data.font_inc_rect(), x, y);
                let new_ff = pt_in_rect(data.font_family_btn_rect(), x, y);
                if new_swatch != data.hover_swatch
                    || new_custom != data.hover_custom
                    || new_slider != data.hover_slider
                    || new_dec != data.hover_font_dec
                    || new_inc != data.hover_font_inc
                    || new_ff != data.hover_font_btn
                {
                    data.hover_swatch = new_swatch;
                    data.hover_custom = new_custom;
                    data.hover_slider = new_slider;
                    data.hover_font_dec = new_dec;
                    data.hover_font_inc = new_inc;
                    data.hover_font_btn = new_ff;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = ScreenToClient(hwnd, &mut pt);
            if let Some(data) = get_data(hwnd) {
                let over = data.hit_swatch(pt.x, pt.y).is_some()
                    || pt_in_rect(data.custom_btn_rect(), pt.x, pt.y)
                    || pt_in_rect(data.slider_track_rect(), pt.x, pt.y)
                    || pt_in_rect(data.font_dec_rect(), pt.x, pt.y)
                    || pt_in_rect(data.font_inc_rect(), pt.x, pt.y)
                    || pt_in_rect(data.font_family_btn_rect(), pt.x, pt.y);
                if over {
                    if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(cur);
                        return LRESULT(1);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if let Some(data) = get_data(hwnd) {
                if let Some(idx) = data.hit_swatch(x, y) {
                    apply_color(data, COLOR_PRESETS[idx].rgb, hwnd);
                    return LRESULT(0);
                }
                if pt_in_rect(data.slider_track_rect(), x, y) {
                    data.dragging_slider = true;
                    SetCapture(hwnd);
                    let pct = data.pct_from_x(x);
                    apply_opacity(data, pct, hwnd);
                    return LRESULT(0);
                }
                if pt_in_rect(data.custom_btn_rect(), x, y) {
                    data.picking_modal = true;
                    let picked = ui::pick_custom_color(hwnd, data.current_color);
                    data.picking_modal = false;
                    if let Some(rgb) = picked {
                        apply_color(data, rgb, hwnd);
                    }
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    return LRESULT(0);
                }
                if pt_in_rect(data.font_dec_rect(), x, y) {
                    apply_font_size(data, data.current_font_size.saturating_sub(1), hwnd);
                    return LRESULT(0);
                }
                if pt_in_rect(data.font_inc_rect(), x, y) {
                    apply_font_size(data, data.current_font_size.saturating_add(1), hwnd);
                    return LRESULT(0);
                }
                if pt_in_rect(data.font_family_btn_rect(), x, y) {
                    data.picking_modal = true;
                    let cur = data.current_font_family.clone();
                    let picked = dialogs::show_font_picker_dialog(hwnd, &cur);
                    data.picking_modal = false;
                    if let Some(font_name) = picked {
                        apply_font_family(data, font_name, hwnd);
                    }
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    return LRESULT(0);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(data) = get_data(hwnd) {
                if data.dragging_slider {
                    data.dragging_slider = false;
                    let _ = ReleaseCapture();
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let state_act = (wparam.0 & 0xFFFF) as u32;
            if state_act == WA_INACTIVE {
                let picking = get_data(hwnd).map(|d| d.picking_modal).unwrap_or(false);
                if !picking {
                    state::flush_if_dirty();
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            state::with_app_mut(|a| {
                if a.style_popup_hwnd == Some(hwnd) {
                    a.style_popup_hwnd = None;
                }
            });
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut StylePopupData;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
