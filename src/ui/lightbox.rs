use std::sync::Once;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, InvalidateRect, SelectObject, SetStretchBltMode, StretchBlt, DT_CENTER, DT_LEFT,
    DT_SINGLELINE, DT_VCENTER, HALFTONE, HBITMAP, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics,
    GetWindowLongPtrW, LoadCursorW, RegisterClassExW, SetWindowLongPtrW, ShowWindow,
    GWLP_USERDATA, IDC_ARROW, IDC_HAND, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WINDOW_EX_STYLE,
    WM_CREATE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_SIZE, WNDCLASSEXW,
    WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
};

use crate::clipboard;
use crate::state;
use crate::ui::gfx::{argb, Canvas};
use crate::ui::{self, manager, sticky};

const LIGHTBOX_CLASS: PCWSTR = w!("MiniNoteImageLightboxClass");
static REGISTER: Once = Once::new();

struct LightboxState {
    note_id: String,
    blob_id: String,
    raw_png: Vec<u8>,
    hbmp: HBITMAP,
    img_w: i32,
    img_h: i32,
    zoom: f32, // 0.0 means "fit to window"
    pan_x: f32,
    pan_y: f32,
    dragging: bool,
    drag_last_x: i32,
    drag_last_y: i32,
    dpi: u32,
    hover_btn: Option<usize>,
}

const TOOLBAR_BTNS: &[&str] = &["放大", "缩小", "适应", "复制图片", "另存为", "删除"];

impl LightboxState {
    fn toolbar_height(&self) -> i32 {
        ui::scale_px(44, self.dpi)
    }

    fn btn_rect(&self, client_w: i32, idx: usize) -> RECT {
        let d = self.dpi;
        let bw = ui::scale_px(68, d);
        let bh = ui::scale_px(28, d);
        let gap = ui::scale_px(6, d);
        let total = TOOLBAR_BTNS.len() as i32;
        let right_margin = ui::scale_px(12, d);
        let right = client_w - right_margin - (total - 1 - idx as i32) * (bw + gap);
        let top = (self.toolbar_height() - bh) / 2;
        RECT {
            left: right - bw,
            top,
            right,
            bottom: top + bh,
        }
    }

    fn effective_scale(&self, canvas_w: i32, canvas_h: i32) -> f32 {
        if self.zoom > 0.01 {
            return self.zoom;
        }
        let pad = ui::scale_px(24, self.dpi) as f32;
        let avail_w = (canvas_w as f32 - pad).max(32.0);
        let avail_h = (canvas_h as f32 - pad).max(32.0);
        (avail_w / self.img_w as f32)
            .min(avail_h / self.img_h as f32)
            .min(1.0)
    }
}

pub fn open_image_lightbox(owner: HWND, note_id: &str, blob_id: &str) {
    let raw_png = match state::with_app(|a| a.load_image_bytes(note_id, blob_id)) {
        Ok(b) => b,
        Err(e) => {
            ui::msg_error(owner, "打开图片失败", &e);
            return;
        }
    };

    let Some((hbmp, w, h)) = ui::create_hbitmap_from_encoded(&raw_png) else {
        ui::msg_error(owner, "打开图片失败", "图片解码失败");
        return;
    };

    unsafe {
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(_) => {
                let _ = DeleteObject(hbmp);
                return;
            }
        };
        REGISTER.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(lightbox_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: LIGHTBOX_CLASS,
                hIcon: ui::create_app_hicon(32),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        });

        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        let win_w = (w as i32 + 80).clamp(620, (scr_w as f32 * 0.85) as i32);
        let win_h = (h as i32 + 120).clamp(460, (scr_h as f32 * 0.85) as i32);
        let x = (scr_w - win_w) / 2;
        let y = (scr_h - win_h) / 2;

        let st = Box::new(LightboxState {
            note_id: note_id.to_string(),
            blob_id: blob_id.to_string(),
            raw_png,
            hbmp,
            img_w: w as i32,
            img_h: h as i32,
            zoom: 0.0,
            pan_x: 0.0,
            pan_y: 0.0,
            dragging: false,
            drag_last_x: 0,
            drag_last_y: 0,
            dpi: 96,
            hover_btn: None,
        });
        let raw = Box::into_raw(st);

        let title = ui::to_wide(&format!("图片预览 ({w} × {h}) - MiniNote"));
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            LIGHTBOX_CLASS,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            x,
            y,
            win_w,
            win_h,
            owner,
            None,
            hinst,
            Some(raw as *const _),
        ) {
            Ok(hw) => hw,
            Err(_) => {
                let boxed = Box::from_raw(raw);
                let _ = DeleteObject(boxed.hbmp);
                return;
            }
        };

        ui::set_immersive_dark_titlebar(hwnd, true);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
}

unsafe fn get_st(hwnd: HWND) -> Option<&'static mut LightboxState> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LightboxState;
    if ptr.is_null() {
        None
    } else {
        Some(&mut *ptr)
    }
}

unsafe extern "system" fn lightbox_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            if let Some(st) = get_st(hwnd) {
                st.dpi = ui::window_dpi(hwnd);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            let ch = rc.bottom - rc.top;

            if cw > 0 && ch > 0 {
                let mem = CreateCompatibleDC(hdc);
                let bmp = CreateCompatibleBitmap(hdc, cw, ch);
                let old = SelectObject(mem, HGDIOBJ(bmp.0));

                if let Some(st) = get_st(hwnd) {
                    let tb_h = st.toolbar_height();
                    // Dark canvas background
                    ui::fill_solid_rect(mem, rc, 0x181B20);

                    // Draw image on canvas below toolbar
                    let canvas_h = (ch - tb_h).max(1);
                    let scale = st.effective_scale(cw, canvas_h);
                    let draw_w = (st.img_w as f32 * scale).round().max(1.0) as i32;
                    let draw_h = (st.img_h as f32 * scale).round().max(1.0) as i32;
                    let x = (cw - draw_w) / 2 + st.pan_x.round() as i32;
                    let y = tb_h + (canvas_h - draw_h) / 2 + st.pan_y.round() as i32;

                    let img_dc = CreateCompatibleDC(mem);
                    let old_img = SelectObject(img_dc, HGDIOBJ(st.hbmp.0));
                    SetStretchBltMode(mem, HALFTONE);
                    let _ = StretchBlt(
                        mem,
                        x,
                        y,
                        draw_w,
                        draw_h,
                        img_dc,
                        0,
                        0,
                        st.img_w,
                        st.img_h,
                        SRCCOPY,
                    );
                    SelectObject(img_dc, old_img);
                    let _ = DeleteDC(img_dc);

                    // Top toolbar overlay with smooth GDI+ buttons
                    ui::fill_solid_rect(
                        mem,
                        RECT {
                            left: 0,
                            top: 0,
                            right: cw,
                            bottom: tb_h,
                        },
                        0x1E222A,
                    );
                    if let Some(cv) = Canvas::from_hdc(mem) {
                        cv.fill_rect(0.0, (tb_h - 1) as f32, cw as f32, 1.0, argb(30, 0xFFFFFF));
                        for idx in 0..TOOLBAR_BTNS.len() {
                            let br = st.btn_rect(cw, idx);
                            let hovered = st.hover_btn == Some(idx);
                            let is_del = idx == 5;
                            let bg = if is_del && hovered {
                                argb(255, 0xDC2626)
                            } else if hovered {
                                argb(255, 0x3B4252)
                            } else {
                                argb(255, 0x2A303C)
                            };
                            cv.fill_round_rect(br, 7.0, bg);
                            cv.stroke_round_rect(br, 7.0, argb(40, 0xFFFFFF), 1.0);
                        }
                    }

                    let font = ui::create_ui_font(9, st.dpi, false);
                    let info = format!(
                        "{} × {}   ·   {}%",
                        st.img_w,
                        st.img_h,
                        (scale * 100.0).round() as i32
                    );
                    ui::draw_text_styled(
                        mem,
                        &info,
                        RECT {
                            left: ui::scale_px(14, st.dpi),
                            top: 0,
                            right: cw / 2,
                            bottom: tb_h,
                        },
                        0xCBD5E1,
                        font,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );

                    for (idx, label) in TOOLBAR_BTNS.iter().enumerate() {
                        let br = st.btn_rect(cw, idx);
                        let hovered = st.hover_btn == Some(idx);
                        let is_del = idx == 5;
                        let fg = if is_del && !hovered { 0xFCA5A5 } else { 0xF1F5F9 };
                        ui::draw_text_styled(
                            mem,
                            label,
                            br,
                            fg,
                            font,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                    let _ = DeleteObject(font);
                }

                let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old);
                let _ = DeleteObject(bmp);
                let _ = DeleteDC(mem);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16 as i16) as f32 / 120.0;
            if let Some(st) = get_st(hwnd) {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let cur = st.effective_scale(rc.right - rc.left, rc.bottom - rc.top - st.toolbar_height());
                let factor = if delta > 0.0 { 1.15 } else { 1.0 / 1.15 };
                st.zoom = (cur * factor).clamp(0.15, 5.0);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            if let Some(st) = get_st(hwnd) {
                if y < st.toolbar_height() {
                    for idx in 0..TOOLBAR_BTNS.len() {
                        let br = st.btn_rect(cw, idx);
                        if x >= br.left && x < br.right && y >= br.top && y < br.bottom {
                            match idx {
                                0 => {
                                    let cur = st.effective_scale(cw, rc.bottom - rc.top - st.toolbar_height());
                                    st.zoom = (cur * 1.25).min(5.0);
                                    let _ = InvalidateRect(hwnd, None, false);
                                }
                                1 => {
                                    let cur = st.effective_scale(cw, rc.bottom - rc.top - st.toolbar_height());
                                    st.zoom = (cur / 1.25).max(0.15);
                                    let _ = InvalidateRect(hwnd, None, false);
                                }
                                2 => {
                                    st.zoom = 0.0;
                                    st.pan_x = 0.0;
                                    st.pan_y = 0.0;
                                    let _ = InvalidateRect(hwnd, None, false);
                                }
                                3 => {
                                    if let Err(e) = clipboard::write_image_to_clipboard(hwnd, &st.raw_png) {
                                        ui::msg_error(hwnd, "复制失败", &e);
                                    } else {
                                        ui::msg_info(hwnd, "MiniNote", "已复制图片到剪贴板");
                                    }
                                }
                                4 => {
                                    if let Some(path) = ui::save_image_file_dialog(hwnd, "mininote_image.png") {
                                        if let Err(e) = std::fs::write(&path, &st.raw_png) {
                                            ui::msg_error(hwnd, "保存失败", &e.to_string());
                                        }
                                    }
                                }
                                5 => {
                                    if ui::msg_confirm(hwnd, "删除图片", "确定要从此便签中删除这张图片吗？") {
                                        let nid = st.note_id.clone();
                                        let bid = st.blob_id.clone();
                                        let _ = state::with_app_mut(|a| a.delete_image_from_note(&nid, &bid));
                                        sticky::refresh_sticky(&nid);
                                        manager::refresh_manager();
                                        let _ = DestroyWindow(hwnd);
                                    }
                                }
                                _ => {}
                            }
                            return LRESULT(0);
                        }
                    }
                    return LRESULT(0);
                }

                st.dragging = true;
                st.drag_last_x = x;
                st.drag_last_y = y;
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            if let Some(st) = get_st(hwnd) {
                if st.dragging {
                    st.pan_x += (x - st.drag_last_x) as f32;
                    st.pan_y += (y - st.drag_last_y) as f32;
                    st.drag_last_x = x;
                    st.drag_last_y = y;
                    let _ = InvalidateRect(hwnd, None, false);
                } else {
                    let mut nh = None;
                    if y < st.toolbar_height() {
                        for idx in 0..TOOLBAR_BTNS.len() {
                            let br = st.btn_rect(cw, idx);
                            if x >= br.left && x < br.right && y >= br.top && y < br.bottom {
                                nh = Some(idx);
                                break;
                            }
                        }
                    }
                    if nh != st.hover_btn {
                        st.hover_btn = nh;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = get_st(hwnd) {
                if st.dragging {
                    st.dragging = false;
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if let Some(st) = get_st(hwnd) {
                if st.hover_btn.is_some() {
                    if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                        windows::Win32::UI::WindowsAndMessaging::SetCursor(cur);
                        return LRESULT(1);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_ESCAPE.0 as usize {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LightboxState;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let boxed = Box::from_raw(ptr);
                if !boxed.hbmp.0.is_null() {
                    let _ = DeleteObject(boxed.hbmp);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
