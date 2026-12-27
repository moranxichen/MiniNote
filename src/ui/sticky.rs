use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Once;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DeleteDC,
    DeleteObject, EndPaint, InvalidateRect, ScreenToClient, SelectObject, SetBkColor, SetTextColor,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, HBITMAP, HBRUSH, HDC, HFONT,
    HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::RichEdit::{
    CHARFORMAT2W, CFM_COLOR, CFM_FACE, CFM_SIZE, EM_EXLIMITTEXT, EM_SETBKGNDCOLOR,
    EM_SETCHARFORMAT, EM_SETEVENTMASK, EM_SETPARAFORMAT, ENM_CHANGE, PARAFORMAT2,
    PFM_LINESPACING, SCF_ALL, SCF_DEFAULT,
};
use windows::Win32::UI::Controls::{EM_REPLACESEL, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_RETURN,
    VK_V,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowRect, KillTimer,
    LoadCursorW, MoveWindow, RegisterClassExW, SendMessageW, SetCursor, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    ShowWindow, TrackPopupMenu, CREATESTRUCTW, CS_DBLCLKS, CS_DROPSHADOW, EN_CHANGE,
    ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_PASSWORD, ES_WANTRETURN, GWLP_USERDATA,
    GWLP_WNDPROC, HMENU, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT,
    HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    LWA_ALPHA, MF_SEPARATOR, MF_STRING, MINMAXINFO, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SW_HIDE, SW_SHOW, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TPM_TOPALIGN, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_COMMAND, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCRBUTTONUP, WM_PAINT, WM_PASTE, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WM_SIZE,
    WM_TIMER, WNDCLASSEXW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

use crate::alarm;
use crate::clipboard;
use crate::model::{accent_for_note, border_tint, header_tint, is_dark_color, ImageRef};
use crate::state;
use crate::ui::gfx::{argb, Canvas, IconKind};
use crate::ui::{self, dialogs, lightbox, manager, style_popup, WM_APP_REFRESH_NOTE};

const STICKY_CLASS: PCWSTR = w!("MiniNoteStickyWindowClass");
static REGISTER: Once = Once::new();

const ID_RICHEDIT: usize = 101;
const ID_LOCK_INPUT: usize = 102;
const TIMER_ZOOM_HINT: usize = 10;

const CMD_IMG_VIEW: usize = 3001;
const CMD_IMG_COPY: usize = 3002;
const CMD_IMG_SAVE: usize = 3003;
const CMD_IMG_DELETE: usize = 3004;

const CMD_LOCK_NOW: usize = 3101;
const CMD_LOCK_CHANGE: usize = 3102;
const CMD_LOCK_REMOVE: usize = 3103;
const CMD_RENAME_TITLE: usize = 3104;
const CMD_MOVE_CAT_BASE: usize = 3200;

const HEADER_BTNS_COUNT: usize = 7;

struct CachedThumb {
    blob_id: String,
    hbmp: HBITMAP,
    w: i32,
    h: i32,
}

impl Drop for CachedThumb {
    fn drop(&mut self) {
        if !self.hbmp.0.is_null() {
            unsafe {
                let _ = DeleteObject(self.hbmp);
            }
        }
    }
}

struct StickyWindowState {
    note_id: String,
    dpi: u32,
    edit_hwnd: HWND,
    orig_edit_proc: WNDPROC,
    lock_input_hwnd: HWND,
    orig_lock_input_proc: WNDPROC,
    lock_font: HFONT,
    lock_edit_brush: HBRUSH,
    lock_error: String,
    suppress_change: bool,
    tracking_mouse: bool,
    hover_btn: Option<usize>, // 0..7 right buttons, 100 = left '+' button
    hover_alarm_bar: bool,
    hover_thumb: Option<usize>,
    hover_thumb_del: Option<usize>,
    hover_add_thumb: bool,
    hover_unlock_btn: bool,
    thumbs: Vec<CachedThumb>,
    thumb_scroll_x: i32,
    context_thumb_id: Option<String>,
    // Display snapshot
    color: u32,
    opacity: u8,
    font_size: u16,
    font_family: String,
    zoom_hint: Option<String>,
    pinned: bool,
    is_protected: bool,
    is_unlocked: bool,
    title: String,
    alarm_text: Option<String>,
    category_color: Option<u32>,
}

thread_local! {
    static SUBCLASS_OWNER: std::cell::RefCell<HashMap<isize, (HWND, WNDPROC)>> =
        std::cell::RefCell::new(HashMap::new());
}

impl StickyWindowState {
    fn accent_h(&self) -> i32 {
        ui::scale_px(3, self.dpi).max(2)
    }

    fn header_h(&self) -> i32 {
        ui::scale_px(38, self.dpi)
    }

    fn alarm_bar_h(&self) -> i32 {
        if self.alarm_text.is_some() {
            ui::scale_px(26, self.dpi)
        } else {
            0
        }
    }

    fn thumb_strip_h(&self) -> i32 {
        if self.is_unlocked && !self.thumbs.is_empty() {
            ui::scale_px(90, self.dpi)
        } else {
            0
        }
    }

    fn plus_btn_rect(&self) -> RECT {
        let d = self.dpi;
        let pad = ui::scale_px(7, d);
        let sz = ui::scale_px(24, d);
        let top = self.accent_h() + (self.header_h() - self.accent_h() - sz) / 2;
        RECT {
            left: pad,
            top,
            right: pad + sz,
            bottom: top + sz,
        }
    }

    fn right_btn_rect(&self, client_w: i32, idx: usize) -> RECT {
        let d = self.dpi;
        let bw = ui::scale_px(24, d);
        let bh = ui::scale_px(24, d);
        let gap = ui::scale_px(3, d);
        let right_margin = ui::scale_px(7, d);
        let from_right = (HEADER_BTNS_COUNT - 1 - idx) as i32;
        let right = client_w - right_margin - from_right * (bw + gap);
        let top = self.accent_h() + (self.header_h() - self.accent_h() - bh) / 2;
        RECT {
            left: right - bw,
            top,
            right,
            bottom: top + bh,
        }
    }

    fn title_rect(&self, client_w: i32) -> RECT {
        let plus = self.plus_btn_rect();
        let first_right = self.right_btn_rect(client_w, 0);
        RECT {
            left: plus.right + ui::scale_px(6, self.dpi),
            top: self.accent_h(),
            right: (first_right.left - ui::scale_px(6, self.dpi)).max(plus.right + 10),
            bottom: self.header_h(),
        }
    }

    fn alarm_bar_rect(&self, client_w: i32) -> RECT {
        let top = self.header_h();
        RECT {
            left: 0,
            top,
            right: client_w,
            bottom: top + self.alarm_bar_h(),
        }
    }

    fn thumb_strip_rect(&self, client_w: i32, client_h: i32) -> RECT {
        let sh = self.thumb_strip_h();
        RECT {
            left: 0,
            top: (client_h - sh).max(self.header_h()),
            right: client_w,
            bottom: client_h,
        }
    }

    fn thumb_card_rect(&self, client_w: i32, client_h: i32, idx: usize) -> RECT {
        let strip = self.thumb_strip_rect(client_w, client_h);
        let d = self.dpi;
        let card_w = ui::scale_px(76, d);
        let card_h = ui::scale_px(68, d);
        let gap = ui::scale_px(9, d);
        let pad_x = ui::scale_px(12, d);
        let left = strip.left + pad_x + (idx as i32) * (card_w + gap) - self.thumb_scroll_x;
        let top = strip.top + (strip.bottom - strip.top - card_h) / 2;
        RECT {
            left,
            top,
            right: left + card_w,
            bottom: top + card_h,
        }
    }

    fn thumb_del_badge_rect(&self, card: RECT) -> RECT {
        let sz = ui::scale_px(18, self.dpi);
        let m = ui::scale_px(3, self.dpi);
        RECT {
            left: card.right - sz - m,
            top: card.top + m,
            right: card.right - m,
            bottom: card.top + m + sz,
        }
    }

    fn add_thumb_card_rect(&self, client_w: i32, client_h: i32) -> RECT {
        let strip = self.thumb_strip_rect(client_w, client_h);
        let d = self.dpi;
        let card_w = ui::scale_px(76, d);
        let gap = ui::scale_px(9, d);
        let pad_x = ui::scale_px(12, d);
        let add_w = ui::scale_px(44, d);
        let card_h = ui::scale_px(68, d);
        let left = strip.left + pad_x + (self.thumbs.len() as i32) * (card_w + gap) - self.thumb_scroll_x;
        let top = strip.top + (strip.bottom - strip.top - card_h) / 2;
        RECT {
            left,
            top,
            right: left + add_w,
            bottom: top + card_h,
        }
    }

    fn lock_input_box_rect(&self, cw: i32, ch: i32) -> RECT {
        let d = self.dpi;
        let top = self.header_h() + self.alarm_bar_h();
        let body_h = (ch - top).max(140);
        let cy = top + body_h / 2;
        let box_w = (cw - ui::scale_px(64, d)).clamp(ui::scale_px(156, d), ui::scale_px(244, d));
        let box_h = ui::scale_px(34, d);
        let left = (cw - box_w) / 2;
        let y = cy + ui::scale_px(8, d);
        RECT {
            left,
            top: y,
            right: left + box_w,
            bottom: y + box_h,
        }
    }

    fn lock_unlock_btn_rect(&self, cw: i32, ch: i32) -> RECT {
        let d = self.dpi;
        let input_rc = self.lock_input_box_rect(cw, ch);
        let btn_w = ui::scale_px(116, d);
        let btn_h = ui::scale_px(32, d);
        let left = (cw - btn_w) / 2;
        let top = input_rc.bottom + ui::scale_px(12, d);
        RECT {
            left,
            top,
            right: left + btn_w,
            bottom: top + btn_h,
        }
    }

    fn hit_header_button(&self, client_w: i32, x: i32, y: i32) -> Option<usize> {
        if pt_in(self.plus_btn_rect(), x, y) {
            return Some(100);
        }
        for i in 0..HEADER_BTNS_COUNT {
            if pt_in(self.right_btn_rect(client_w, i), x, y) {
                return Some(i);
            }
        }
        None
    }
}

fn pt_in(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub fn apply_sticky_opacity(hwnd: HWND, alpha: u8) {
    if !hwnd.0.is_null() {
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha.clamp(77, 255), LWA_ALPHA);
        }
    }
}

pub fn open_or_focus_sticky(note_id: &str) {
    let existing = state::with_app(|a| a.sticky_windows.get(note_id).copied());
    if let Some(hwnd) = existing {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        refresh_sticky(note_id);
        return;
    }

    let snapshot = state::with_app_mut(|a| {
        if let Some(n) = a.find_note_mut(note_id) {
            n.is_open = true;
            a.dirty = true;
        }
        a.find_note(note_id)
            .map(|n| (n.x, n.y, n.width, n.height, n.opacity, n.pinned))
    });

    let Some((x, y, w, h, opacity, pinned)) = snapshot else {
        return;
    };

    let (cx, cy, cw, ch) = ui::clamp_window_to_workarea(x, y, w, h);

    unsafe {
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(_) => return,
        };
        REGISTER.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS | CS_DROPSHADOW,
                lpfnWndProc: Some(sticky_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: STICKY_CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        });

        let st = Box::new(StickyWindowState {
            note_id: note_id.to_string(),
            dpi: 96,
            edit_hwnd: HWND::default(),
            orig_edit_proc: None,
            lock_input_hwnd: HWND::default(),
            orig_lock_input_proc: None,
            lock_font: HFONT::default(),
            lock_edit_brush: CreateSolidBrush(ui::rgb_to_colorref(0xFFFFFF)),
            lock_error: String::new(),
            suppress_change: false,
            tracking_mouse: false,
            hover_btn: None,
            hover_alarm_bar: false,
            hover_thumb: None,
            hover_thumb_del: None,
            hover_add_thumb: false,
            hover_unlock_btn: false,
            thumbs: Vec::new(),
            thumb_scroll_x: 0,
            context_thumb_id: None,
            color: 0xFFF6CC,
            opacity,
            font_size: 10,
            font_family: "Microsoft YaHei UI".to_string(),
            zoom_hint: None,
            pinned,
            is_protected: false,
            is_unlocked: true,
            title: String::new(),
            alarm_text: None,
            category_color: None,
        });
        let raw = Box::into_raw(st);

        let mut ex_style = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
        if pinned {
            ex_style |= WS_EX_TOPMOST;
        }

        let hwnd = match CreateWindowExW(
            ex_style,
            STICKY_CLASS,
            w!("MiniNote"),
            WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            cx,
            cy,
            cw,
            ch,
            None,
            None,
            hinst,
            Some(raw as *const _),
        ) {
            Ok(hw) => hw,
            Err(_) => {
                let b = Box::from_raw(raw);
                let _ = DeleteObject(b.lock_edit_brush);
                return;
            }
        };

        ui::enable_rounded_corners(hwnd);
        apply_sticky_opacity(hwnd, opacity);
        DragAcceptFiles(hwnd, true);

        state::with_app_mut(|a| {
            a.sticky_windows.insert(note_id.to_string(), hwnd);
        });

        sync_sticky_from_state(hwnd, true);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn refresh_sticky(note_id: &str) {
    let hwnd = state::with_app(|a| a.sticky_windows.get(note_id).copied());
    if let Some(hw) = hwnd {
        unsafe {
            SendMessageW(hw, WM_APP_REFRESH_NOTE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn refresh_all_open_stickies() {
    let handles: Vec<HWND> = state::with_app(|a| a.sticky_windows.values().copied().collect());
    unsafe {
        for hw in handles {
            SendMessageW(hw, WM_APP_REFRESH_NOTE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn close_sticky_if_open(note_id: &str) {
    let hwnd = state::with_app_mut(|a| a.sticky_windows.remove(note_id));
    if let Some(hw) = hwnd {
        unsafe {
            let _ = DestroyWindow(hw);
        }
    }
}

pub fn open_all_saved_desktop_notes() {
    let ids: Vec<String> = state::with_app(|a| {
        a.vault
            .notes
            .iter()
            .filter(|n| n.is_open)
            .map(|n| n.id.clone())
            .collect()
    });
    for id in ids {
        open_or_focus_sticky(&id);
    }
}

pub fn open_all_notes_on_desktop() {
    let ids: Vec<String> = state::with_app_mut(|a| {
        for n in &mut a.vault.notes {
            n.is_open = true;
        }
        a.dirty = true;
        a.vault.notes.iter().map(|n| n.id.clone()).collect()
    });
    for id in ids {
        open_or_focus_sticky(&id);
    }
}

pub fn hide_all_desktop_notes() {
    let handles: Vec<HWND> = state::with_app_mut(|a| {
        for n in &mut a.vault.notes {
            n.is_open = false;
        }
        a.dirty = true;
        a.sticky_windows.drain().map(|(_, h)| h).collect()
    });
    unsafe {
        for h in handles {
            let _ = DestroyWindow(h);
        }
    }
    state::flush_if_dirty();
}

pub fn close_all_sticky_windows_without_changing_open_flag() {
    let handles: Vec<HWND> = state::with_app_mut(|a| {
        a.sticky_windows.drain().map(|(_, h)| h).collect()
    });
    unsafe {
        for h in handles {
            let _ = DestroyWindow(h);
        }
    }
}

unsafe fn get_st(hwnd: HWND) -> Option<&'static mut StickyWindowState> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut StickyWindowState;
    if ptr.is_null() {
        None
    } else {
        Some(&mut *ptr)
    }
}

unsafe fn sync_sticky_from_state(hwnd: HWND, reload_text: bool) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    let nid = st.note_id.clone();

    let snap = state::with_app(|a| {
        let note = a.find_note(&nid)?;
        let is_unlocked = a.is_note_unlocked(&nid);
        let body = a.get_note_visible_body(&nid);
        let alarm_text = note.alarm.as_ref().and_then(|al| {
            if al.enabled {
                Some(alarm::format_alarm_summary(al))
            } else {
                None
            }
        });
        let cat_color = note.category_id.as_deref().and_then(|cid| {
            a.vault
                .categories
                .iter()
                .find(|c| c.id == cid)
                .map(|c| c.color)
        });
        let font_family = note
            .resolved_font_family(&a.vault.settings.default_font_family)
            .to_string();
        Some((
            note.color,
            note.opacity,
            note.font_size,
            font_family,
            note.pinned,
            note.is_password_protected(),
            is_unlocked,
            note.display_title(),
            alarm_text,
            cat_color,
            body,
        ))
    });

    let Some((
        color,
        opacity,
        font_size,
        font_family,
        pinned,
        is_protected,
        is_unlocked,
        title,
        alarm_text,
        cat_color,
        body,
    )) = snap
    else {
        let _ = DestroyWindow(hwnd);
        return;
    };

    let was_unlocked = st.is_unlocked;
    st.color = color;
    st.opacity = opacity;
    st.font_size = font_size;
    st.font_family = font_family;
    st.pinned = pinned;
    st.is_protected = is_protected;
    st.is_unlocked = is_unlocked;
    st.title = title;
    st.alarm_text = alarm_text;
    st.category_color = cat_color;

    ui::set_dwm_border_color(hwnd, border_tint(color));
    apply_sticky_opacity(hwnd, opacity);
    let _ = SetWindowPos(
        hwnd,
        if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST },
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );

    // Update lock input background brush to match light/dark theme
    let edit_bg = if is_dark_color(color) { 0x1A1E26 } else { 0xFFFFFF };
    let old_br = st.lock_edit_brush;
    st.lock_edit_brush = CreateSolidBrush(ui::rgb_to_colorref(edit_bg));
    if !old_br.0.is_null() {
        let _ = DeleteObject(old_br);
    }

    if is_unlocked {
        st.lock_error.clear();
        let _ = ShowWindow(st.lock_input_hwnd, SW_HIDE);
        let _ = SetWindowTextW(st.lock_input_hwnd, w!(""));
        let _ = ShowWindow(st.edit_hwnd, SW_SHOW);

        // Guard EN_CHANGE across BOTH styling and SetWindowTextW so empty init never overwrites note body!
        st.suppress_change = true;
        if let Some((content, images)) = body {
            if reload_text || !was_unlocked {
                let wtxt = ui::to_wide(&content);
                let _ = SetWindowTextW(st.edit_hwnd, PCWSTR(wtxt.as_ptr()));
            }
            apply_richedit_style(st.edit_hwnd, color, font_size, &st.font_family);
            sync_thumbnails(st, &images);
        } else {
            apply_richedit_style(st.edit_hwnd, color, font_size, &st.font_family);
        }
        st.suppress_change = false;
    } else {
        st.suppress_change = true;
        let _ = SetWindowTextW(st.edit_hwnd, w!(""));
        st.suppress_change = false;
        st.thumbs.clear();
        st.thumb_scroll_x = 0;

        let _ = ShowWindow(st.edit_hwnd, SW_HIDE);
        let _ = ShowWindow(st.lock_input_hwnd, SW_SHOW);
    }

    layout_children(hwnd);
    let _ = InvalidateRect(hwnd, None, false);
}

unsafe fn sync_thumbnails(st: &mut StickyWindowState, images: &[ImageRef]) {
    let same = st.thumbs.len() == images.len()
        && st
            .thumbs
            .iter()
            .zip(images.iter())
            .all(|(t, r)| t.blob_id == r.id);
    if same {
        return;
    }

    let mut existing: HashMap<String, CachedThumb> = st
        .thumbs
        .drain(..)
        .map(|t| (t.blob_id.clone(), t))
        .collect();

    let mut next = Vec::with_capacity(images.len());
    for img_ref in images {
        if let Some(cached) = existing.remove(&img_ref.id) {
            next.push(cached);
        } else if let Ok(raw) = state::with_app(|a| a.load_image_bytes(&st.note_id, &img_ref.id)) {
            if let Some((hbmp, w, h)) = ui::create_hbitmap_from_encoded(&raw) {
                next.push(CachedThumb {
                    blob_id: img_ref.id.clone(),
                    hbmp,
                    w: w as i32,
                    h: h as i32,
                });
            }
        }
    }
    st.thumbs = next;
    st.thumb_scroll_x = 0;
}

unsafe fn apply_richedit_style(edit: HWND, bg_rgb: u32, font_size_pt: u16, font_family: &str) {
    if edit.0.is_null() {
        return;
    }
    let bg = ui::rgb_to_colorref(bg_rgb);
    SendMessageW(edit, EM_SETBKGNDCOLOR, WPARAM(0), LPARAM(bg.0 as isize));

    let text_rgb = if is_dark_color(bg_rgb) {
        0xE9EEF5
    } else {
        0x262D38
    };
    let mut cf = CHARFORMAT2W::default();
    cf.Base.cbSize = std::mem::size_of::<CHARFORMAT2W>() as u32;
    cf.Base.dwMask = CFM_COLOR | CFM_FACE | CFM_SIZE;
    cf.Base.crTextColor = ui::rgb_to_colorref(text_rgb);
    cf.Base.yHeight = (font_size_pt as i32) * 20;
    let chosen_face = if font_family.trim().is_empty() {
        "Microsoft YaHei UI"
    } else {
        font_family
    };
    let face = ui::to_wide(chosen_face);
    let flen = face.len().min(cf.Base.szFaceName.len() - 1);
    cf.Base.szFaceName[..flen].copy_from_slice(&face[..flen]);

    SendMessageW(
        edit,
        EM_SETCHARFORMAT,
        WPARAM(SCF_ALL as usize),
        LPARAM(&cf as *const _ as isize),
    );
    SendMessageW(
        edit,
        EM_SETCHARFORMAT,
        WPARAM(SCF_DEFAULT as usize),
        LPARAM(&cf as *const _ as isize),
    );

    // Comfortable 1.25x line spacing (25/20) for crisp editorial readability
    let mut pf = PARAFORMAT2::default();
    pf.Base.cbSize = std::mem::size_of::<PARAFORMAT2>() as u32;
    pf.Base.dwMask = PFM_LINESPACING;
    pf.bLineSpacingRule = 5;
    pf.dyLineSpacing = 25;
    SendMessageW(edit, EM_SETPARAFORMAT, WPARAM(0), LPARAM(&pf as *const _ as isize));
}

unsafe fn layout_children(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    let d = st.dpi;

    let top = st.header_h() + st.alarm_bar_h();
    let bottom = (ch - st.thumb_strip_h() - ui::scale_px(10, d)).max(top + 20);
    let pad_x = ui::scale_px(14, d);
    let pad_top = ui::scale_px(10, d);

    if st.is_unlocked {
        let _ = MoveWindow(
            st.edit_hwnd,
            pad_x,
            top + pad_top,
            (cw - pad_x * 2).max(20),
            (bottom - (top + pad_top)).max(20),
            true,
        );
    } else {
        let box_rc = st.lock_input_box_rect(cw, ch);
        let pad_in = ui::scale_px(10, d);
        let ed_h = ui::scale_px(20, d);
        let _ = MoveWindow(
            st.lock_input_hwnd,
            box_rc.left + pad_in,
            box_rc.top + (box_rc.bottom - box_rc.top - ed_h) / 2,
            (box_rc.right - box_rc.left - pad_in * 2).max(40),
            ed_h,
            true,
        );
    }
}

unsafe fn attempt_unlock(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    let pwd = ui::get_window_text(st.lock_input_hwnd);
    if pwd.is_empty() {
        st.lock_error = "请输入访问密码".to_string();
        let _ = InvalidateRect(hwnd, None, false);
        return;
    }
    let nid = st.note_id.clone();
    match state::with_app_mut(|a| a.unlock_note(&nid, &pwd)) {
        Ok(()) => {
            sync_sticky_from_state(hwnd, true);
            let _ = SetFocus(st.edit_hwnd);
            manager::refresh_manager();
        }
        Err(e) => {
            st.lock_error = e;
            let _ = SetWindowTextW(st.lock_input_hwnd, w!(""));
            let _ = SetFocus(st.lock_input_hwnd);
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

unsafe fn handle_paste_into_sticky(sticky_hwnd: HWND) -> bool {
    let Some(st) = get_st(sticky_hwnd) else {
        return false;
    };
    if !st.is_unlocked {
        return false;
    }
    match clipboard::read_clipboard_images(sticky_hwnd) {
        Ok(imgs) if !imgs.is_empty() => {
            let nid = st.note_id.clone();
            let mut added = 0usize;
            for img in imgs {
                if state::with_app_mut(|a| a.add_image_to_note(&nid, img)).is_ok() {
                    added += 1;
                }
            }
            if added > 0 {
                sync_sticky_from_state(sticky_hwnd, false);
                manager::refresh_manager();
                return true;
            }
        }
        Err(e) => {
            ui::msg_error(sticky_hwnd, "粘贴图片失败", &e);
            return true;
        }
        _ => {}
    }
    false
}

unsafe fn handle_drop_files(sticky_hwnd: HWND, hdrop: HDROP) {
    let count = DragQueryFileW(hdrop, u32::MAX, None);
    let mut paths = Vec::new();
    for i in 0..count.min(16) {
        let len = DragQueryFileW(hdrop, i, None) as usize;
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; len + 1];
        DragQueryFileW(hdrop, i, Some(&mut buf));
        let s = String::from_utf16_lossy(&buf[..len]);
        let p = PathBuf::from(s);
        if clipboard::is_supported_image_ext(&p) {
            paths.push(p);
        }
    }
    DragFinish(hdrop);

    if paths.is_empty() {
        return;
    }
    let Some(st) = get_st(sticky_hwnd) else {
        return;
    };
    if !st.is_unlocked {
        ui::msg_info(sticky_hwnd, "MiniNote", "请先输入密码解锁此便签后再拖入图片");
        return;
    }
    let nid = st.note_id.clone();
    let mut added = 0;
    for p in paths {
        if let Ok(decoded) = clipboard::load_image_from_path(&p) {
            if state::with_app_mut(|a| a.add_image_to_note(&nid, decoded)).is_ok() {
                added += 1;
            }
        }
    }
    if added > 0 {
        sync_sticky_from_state(sticky_hwnd, false);
        manager::refresh_manager();
    }
}

unsafe fn adjust_sticky_font_size(sticky_hwnd: HWND, delta_pt: i32) {
    let Some(st) = get_st(sticky_hwnd) else {
        return;
    };
    if !st.is_unlocked {
        return;
    }
    let next = (st.font_size as i32 + delta_pt).clamp(8, 36) as u16;
    if next != st.font_size {
        st.font_size = next;
        let nid = st.note_id.clone();
        state::with_app_mut(|a| {
            if let Some(n) = a.find_note_mut(&nid) {
                n.font_size = next;
                a.dirty = true;
            }
        });
        st.suppress_change = true;
        apply_richedit_style(st.edit_hwnd, st.color, st.font_size, &st.font_family);
        st.suppress_change = false;
    }
    st.zoom_hint = Some(format!("字号 {} 号", st.font_size));
    SetTimer(sticky_hwnd, TIMER_ZOOM_HINT, 1100, None);
    let _ = InvalidateRect(sticky_hwnd, None, false);
}

unsafe extern "system" fn richedit_sub_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let info = SUBCLASS_OWNER.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied());
    let Some((owner_sticky, orig)) = info else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    match msg {
        WM_KEYDOWN => {
            let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            if ctrl && wparam.0 == VK_V.0 as usize {
                if handle_paste_into_sticky(owner_sticky) {
                    return LRESULT(0);
                }
                if let Some(txt) = clipboard::read_clipboard_text(owner_sticky) {
                    let wtxt = ui::to_wide(&txt);
                    SendMessageW(hwnd, EM_REPLACESEL, WPARAM(1), LPARAM(wtxt.as_ptr() as isize));
                    return LRESULT(0);
                }
            }
        }
        WM_PASTE => {
            if handle_paste_into_sticky(owner_sticky) {
                return LRESULT(0);
            }
            if let Some(txt) = clipboard::read_clipboard_text(owner_sticky) {
                let wtxt = ui::to_wide(&txt);
                SendMessageW(hwnd, EM_REPLACESEL, WPARAM(1), LPARAM(wtxt.as_ptr() as isize));
                return LRESULT(0);
            }
        }
        WM_DROPFILES => {
            handle_drop_files(owner_sticky, HDROP(wparam.0 as *mut _));
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
            let ctrl = (wparam.0 & 0x0008) != 0
                || (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            if ctrl {
                let step = if delta > 0 { 1 } else if delta < 0 { -1 } else { 0 };
                if step != 0 {
                    adjust_sticky_font_size(owner_sticky, step);
                }
                return LRESULT(0);
            }
            // Smooth wheel scrolling without ugly classic Win32 scrollbar chrome
            const EM_LINESCROLL: u32 = 0x00B6;
            let lines = -delta / 40;
            if lines != 0 {
                SendMessageW(hwnd, EM_LINESCROLL, WPARAM(0), LPARAM(lines as isize));
            }
            return LRESULT(0);
        }
        _ => {}
    }

    CallWindowProcW(orig, hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn lock_input_sub_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let info = SUBCLASS_OWNER.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied());
    let Some((owner_sticky, orig)) = info else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    if msg == WM_KEYDOWN && wparam.0 == VK_RETURN.0 as usize {
        attempt_unlock(owner_sticky);
        return LRESULT(0);
    }
    CallWindowProcW(orig, hwnd, msg, wparam, lparam)
}

unsafe fn pick_and_add_image(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    if !st.is_unlocked {
        ui::msg_info(hwnd, "MiniNote", "请先解锁便签再插入图片");
        return;
    }
    let nid = st.note_id.clone();
    if let Some(path) = ui::pick_image_file_dialog(hwnd) {
        match clipboard::load_image_from_path(&path) {
            Ok(img) => {
                if let Err(e) = state::with_app_mut(|a| a.add_image_to_note(&nid, img)) {
                    ui::msg_error(hwnd, "插入图片失败", &e);
                } else {
                    sync_sticky_from_state(hwnd, false);
                    manager::refresh_manager();
                }
            }
            Err(e) => ui::msg_error(hwnd, "读取图片失败", &e),
        }
    }
}

unsafe fn handle_header_button_click(hwnd: HWND, btn_idx: usize) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    let nid = st.note_id.clone();

    match btn_idx {
        100 => {
            let cat = state::with_app(|a| a.find_note(&nid).and_then(|n| n.category_id.clone()));
            let new_id = state::with_app_mut(|a| a.create_note(cat));
            open_or_focus_sticky(&new_id);
            manager::refresh_manager();
        }
        0 => {
            state::with_app_mut(|a| {
                if let Some(n) = a.find_note_mut(&nid) {
                    n.pinned = !n.pinned;
                    a.dirty = true;
                }
            });
            sync_sticky_from_state(hwnd, false);
            manager::refresh_manager();
        }
        1 => {
            pick_and_add_image(hwnd);
        }
        2 => {
            let mut wr = RECT::default();
            let _ = GetWindowRect(hwnd, &mut wr);
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            let br = st.right_btn_rect(cr.right - cr.left, 2);
            let ax = wr.left + br.left - ui::scale_px(124, st.dpi);
            let ay = wr.top + st.header_h() + 4;
            style_popup::open_style_popup(&nid, hwnd, ax, ay);
        }
        3 => {
            dialogs::show_alarm_dialog(hwnd, &nid);
            sync_sticky_from_state(hwnd, false);
            manager::refresh_manager();
        }
        4 => {
            if !st.is_protected {
                dialogs::show_set_password_dialog(hwnd, &nid);
                sync_sticky_from_state(hwnd, true);
                manager::refresh_manager();
            } else if !st.is_unlocked {
                let _ = SetFocus(st.lock_input_hwnd);
            } else {
                let menu = match CreatePopupMenu() {
                    Ok(m) => m,
                    Err(_) => return,
                };
                let _ = AppendMenuW(menu, MF_STRING, CMD_LOCK_NOW, w!("立即锁定此便签"));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, CMD_LOCK_CHANGE, w!("修改访问密码..."));
                let _ = AppendMenuW(menu, MF_STRING, CMD_LOCK_REMOVE, w!("解除密码保护..."));
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
                let _ = DestroyMenu(menu);
            }
        }
        5 => {
            manager::show_or_focus_manager();
        }
        6 => {
            state::with_app_mut(|a| {
                if let Some(n) = a.find_note_mut(&nid) {
                    n.is_open = false;
                    a.dirty = true;
                }
            });
            state::flush_if_dirty();
            let _ = DestroyWindow(hwnd);
            manager::refresh_manager();
        }
        _ => {}
    }
}

unsafe fn show_header_context_menu(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    let nid = st.note_id.clone();
    let cats: Vec<(String, String, bool)> = state::with_app(|a| {
        let cur = a.find_note(&nid).and_then(|n| n.category_id.clone());
        a.vault
            .categories
            .iter()
            .map(|c| (c.id.clone(), c.name.clone(), cur.as_deref() == Some(c.id.as_str())))
            .collect()
    });

    let menu = match CreatePopupMenu() {
        Ok(m) => m,
        Err(_) => return,
    };
    let _ = AppendMenuW(menu, MF_STRING, CMD_RENAME_TITLE, w!("修改便签标题..."));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    for (idx, (_cid, cname, is_cur)) in cats.iter().enumerate() {
        let label = if *is_cur {
            format!("分类：✓ {cname}")
        } else {
            format!("移动到分类：{cname}")
        };
        let wlbl = ui::to_wide(&label);
        let _ = AppendMenuW(menu, MF_STRING, CMD_MOVE_CAT_BASE + idx, PCWSTR(wlbl.as_ptr()));
    }
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
}

unsafe fn show_thumb_context_menu(hwnd: HWND, blob_id: String) {
    if let Some(st) = get_st(hwnd) {
        st.context_thumb_id = Some(blob_id);
    }
    let menu = match CreatePopupMenu() {
        Ok(m) => m,
        Err(_) => return,
    };
    let _ = AppendMenuW(menu, MF_STRING, CMD_IMG_VIEW, w!("查看大图"));
    let _ = AppendMenuW(menu, MF_STRING, CMD_IMG_COPY, w!("复制图片到剪贴板"));
    let _ = AppendMenuW(menu, MF_STRING, CMD_IMG_SAVE, w!("另存为图片文件..."));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, CMD_IMG_DELETE, w!("删除此图片"));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
}

unsafe extern "system" fn sticky_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            if let Some(st) = get_st(hwnd) {
                st.dpi = ui::window_dpi(hwnd);
                let hinst = GetModuleHandleW(None).unwrap_or_default();

                let edit = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("RICHEDIT50W"),
                    PCWSTR::null(),
                    WS_CHILD
                        | WS_VISIBLE
                        | WINDOW_STYLE(ES_MULTILINE as u32)
                        | WINDOW_STYLE(ES_AUTOVSCROLL as u32)
                        | WINDOW_STYLE(ES_WANTRETURN as u32),
                    0,
                    0,
                    100,
                    100,
                    hwnd,
                    HMENU(ID_RICHEDIT as *mut _),
                    hinst,
                    None,
                )
                .unwrap_or_default();
                st.edit_hwnd = edit;
                SendMessageW(edit, EM_SETEVENTMASK, WPARAM(0), LPARAM(ENM_CHANGE as isize));
                SendMessageW(edit, EM_EXLIMITTEXT, WPARAM(0), LPARAM(2 * 1024 * 1024));
                DragAcceptFiles(edit, true);

                let orig_raw = SetWindowLongPtrW(
                    edit,
                    GWLP_WNDPROC,
                    richedit_sub_proc as *const () as usize as isize,
                );
                let orig_proc: WNDPROC = std::mem::transmute(orig_raw);
                st.orig_edit_proc = orig_proc;
                SUBCLASS_OWNER.with(|m| {
                    m.borrow_mut().insert(edit.0 as isize, (hwnd, orig_proc));
                });

                // Borderless password input hosted inside a crisp GDI+ rounded container
                let lock_font = ui::create_ui_font(10, st.dpi, false);
                st.lock_font = lock_font;
                let lock_input = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    PCWSTR::null(),
                    WS_CHILD
                        | WS_TABSTOP
                        | WINDOW_STYLE(ES_PASSWORD as u32)
                        | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                    0,
                    0,
                    180,
                    22,
                    hwnd,
                    HMENU(ID_LOCK_INPUT as *mut _),
                    hinst,
                    None,
                )
                .unwrap_or_default();
                SendMessageW(lock_input, WM_SETFONT, WPARAM(lock_font.0 as usize), LPARAM(1));
                let orig_lock_raw = SetWindowLongPtrW(
                    lock_input,
                    GWLP_WNDPROC,
                    lock_input_sub_proc as *const () as usize as isize,
                );
                let orig_lock_proc: WNDPROC = std::mem::transmute(orig_lock_raw);
                st.lock_input_hwnd = lock_input;
                st.orig_lock_input_proc = orig_lock_proc;
                SUBCLASS_OWNER.with(|m| {
                    m.borrow_mut()
                        .insert(lock_input.0 as isize, (hwnd, orig_lock_proc));
                });
            }
            LRESULT(0)
        }
        WM_APP_REFRESH_NOTE => {
            sync_sticky_from_state(hwnd, false);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            if let Some(st) = get_st(hwnd) {
                let child = HWND(lparam.0 as *mut _);
                if child == st.lock_input_hwnd {
                    let hdc = HDC(wparam.0 as *mut _);
                    let dark = is_dark_color(st.color);
                    SetBkColor(hdc, ui::rgb_to_colorref(if dark { 0x1A1E26 } else { 0xFFFFFF }));
                    SetTextColor(hdc, ui::rgb_to_colorref(if dark { 0xF1F5F9 } else { 0x0F172A }));
                    return LRESULT(st.lock_edit_brush.0 as isize);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let d = ui::window_dpi(hwnd);
            mmi.ptMinTrackSize.x = ui::scale_px(252, d);
            mmi.ptMinTrackSize.y = ui::scale_px(200, d);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut wr = RECT::default();
            let _ = GetWindowRect(hwnd, &mut wr);
            let d = ui::window_dpi(hwnd);
            let border = ui::scale_px(6, d);
            let corner = ui::scale_px(12, d);

            let lx = sx - wr.left;
            let ty = sy - wr.top;
            let rx = wr.right - sx;
            let by = wr.bottom - sy;

            if lx < corner && ty < corner {
                return LRESULT(HTTOPLEFT as isize);
            }
            if rx < corner && ty < corner {
                return LRESULT(HTTOPRIGHT as isize);
            }
            if lx < corner && by < corner {
                return LRESULT(HTBOTTOMLEFT as isize);
            }
            if rx < corner && by < corner {
                return LRESULT(HTBOTTOMRIGHT as isize);
            }
            if lx < border {
                return LRESULT(HTLEFT as isize);
            }
            if rx < border {
                return LRESULT(HTRIGHT as isize);
            }
            if ty < border {
                return LRESULT(HTTOP as isize);
            }
            if by < border {
                return LRESULT(HTBOTTOM as isize);
            }

            if let Some(st) = get_st(hwnd) {
                let mut pt = POINT { x: sx, y: sy };
                let _ = ScreenToClient(hwnd, &mut pt);
                let mut cr = RECT::default();
                let _ = GetClientRect(hwnd, &mut cr);
                if pt.y < st.header_h()
                    && st.hit_header_button(cr.right - cr.left, pt.x, pt.y).is_none()
                {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_SIZE => {
            layout_children(hwnd);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            if let Some(st) = get_st(hwnd) {
                st.dpi = (wparam.0 & 0xFFFF) as u32;
                if !st.lock_font.0.is_null() {
                    let _ = DeleteObject(st.lock_font);
                }
                let nf = ui::create_ui_font(10, st.dpi, false);
                st.lock_font = nf;
                SendMessageW(st.lock_input_hwnd, WM_SETFONT, WPARAM(nf.0 as usize), LPARAM(1));
            }
            let suggested = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOACTIVATE,
            );
            layout_children(hwnd);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            if let Some(st) = get_st(hwnd) {
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                let nid = st.note_id.clone();
                state::with_app_mut(|a| {
                    if let Some(n) = a.find_note_mut(&nid) {
                        n.x = wr.left;
                        n.y = wr.top;
                        n.width = (wr.right - wr.left).max(252);
                        n.height = (wr.bottom - wr.top).max(200);
                        a.dirty = true;
                    }
                });
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            handle_drop_files(hwnd, HDROP(wparam.0 as *mut _));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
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
                    let d = st.dpi;
                    let dark = is_dark_color(st.color);
                    let hdr_bg = header_tint(st.color);
                    let accent = accent_for_note(st.color);
                    let fg = if dark { 0xF1F5F9 } else { 0x1E2530 };
                    let muted_fg = if dark { 0x94A3B8 } else { 0x64748B };
                    let icon_col = if dark { argb(215, 0xE2E8F0) } else { argb(190, 0x334155) };
                    let hover_pill = if dark { argb(38, 0xFFFFFF) } else { argb(24, 0x0F172A) };
                    let divider_col = if dark { argb(32, 0xFFFFFF) } else { argb(22, 0x0F172A) };

                    ui::fill_solid_rect(mem, rc, st.color);

                    let font_hdr = ui::create_ui_font_semibold(9, d);
                    let font_small = ui::create_ui_font(8, d, false);

                    if let Some(cv) = Canvas::from_hdc(mem) {
                        // Subtle tinted header surface + vibrant 3px top accent strip
                        cv.fill_rect(0.0, 0.0, cw as f32, st.header_h() as f32, argb(255, hdr_bg));
                        cv.fill_rect(0.0, 0.0, cw as f32, st.accent_h() as f32, argb(255, accent));
                        // Hairline header separator
                        cv.fill_rect(0.0, (st.header_h() - 1) as f32, cw as f32, 1.0, divider_col);

                        // Left '+' button
                        let plus = st.plus_btn_rect();
                        if st.hover_btn == Some(100) {
                            cv.fill_round_rect(plus, 6.0, hover_pill);
                        }
                        cv.draw_icon(IconKind::Plus, plus, icon_col, d);

                        // Category color dot
                        let title_rc = st.title_rect(cw);
                        if st.hover_btn.is_none() {
                            if let Some(cat_col) = st.category_color {
                                let rad = ui::scale_px(4, d) as f32;
                                let cy = (title_rc.top + title_rc.bottom) as f32 * 0.5;
                                cv.fill_circle(title_rc.left as f32 + rad, cy, rad, argb(255, cat_col));
                            }
                        }

                        // Right crisp vector icon buttons
                        for idx in 0..HEADER_BTNS_COUNT {
                            let br = st.right_btn_rect(cw, idx);
                            let hovered = st.hover_btn == Some(idx);
                            let active_bg = match idx {
                                0 if st.pinned => Some(argb(235, 0x2563EB)),
                                3 if st.alarm_text.is_some() => Some(argb(38, 0xF59E0B)),
                                4 if st.is_protected => Some(if st.is_unlocked {
                                    argb(36, 0x10B981)
                                } else {
                                    argb(235, 0x7C3AED)
                                }),
                                6 if hovered => Some(argb(235, 0xEF4444)),
                                _ if hovered => Some(hover_pill),
                                _ => None,
                            };
                            if let Some(bg) = active_bg {
                                cv.fill_round_rect(br, 6.0, bg);
                            }

                            let ic_color = match idx {
                                0 if st.pinned => argb(255, 0xFFFFFF),
                                3 if st.alarm_text.is_some() => {
                                    if dark { argb(255, 0xFCD34D) } else { argb(255, 0xD97706) }
                                }
                                4 if st.is_protected => {
                                    if st.is_unlocked {
                                        if dark { argb(255, 0x34D399) } else { argb(255, 0x059669) }
                                    } else {
                                        argb(255, 0xFFFFFF)
                                    }
                                }
                                6 if hovered => argb(255, 0xFFFFFF),
                                _ => icon_col,
                            };

                            let kind = match idx {
                                0 => IconKind::Pin { filled: st.pinned },
                                1 => IconKind::Image,
                                2 => IconKind::Palette { swatch_rgb: accent },
                                3 => IconKind::Bell { active: st.alarm_text.is_some() },
                                4 => IconKind::Lock {
                                    unlocked: st.is_protected && st.is_unlocked,
                                },
                                5 => IconKind::List,
                                _ => IconKind::Close,
                            };
                            cv.draw_icon(kind, br, ic_color, d);
                        }

                        // Optional active alarm micro-banner
                        if st.alarm_text.is_some() {
                            let ab = st.alarm_bar_rect(cw);
                            let ab_bg = if st.hover_alarm_bar {
                                if dark { argb(56, 0xF59E0B) } else { argb(52, 0xF59E0B) }
                            } else if dark {
                                argb(34, 0xF59E0B)
                            } else {
                                argb(32, 0xF59E0B)
                            };
                            cv.fill_rect(ab.left as f32, ab.top as f32, (ab.right - ab.left) as f32, (ab.bottom - ab.top) as f32, ab_bg);
                            cv.fill_rect(ab.left as f32, (ab.bottom - 1) as f32, (ab.right - ab.left) as f32, 1.0, divider_col);
                        }

                        // Modern Lock Overlay visuals
                        if !st.is_unlocked {
                            let top = st.header_h() + st.alarm_bar_h();
                            let body_h = (ch - top).max(140);
                            let cy = top + body_h / 2;
                            let badge_r = ui::scale_px(24, d) as f32;
                            let bx = cw as f32 * 0.5;
                            let by = (cy - ui::scale_px(64, d)) as f32;

                            cv.fill_circle(
                                bx,
                                by,
                                badge_r,
                                if dark { argb(42, 0xA78BFA) } else { argb(28, 0x7C3AED) },
                            );
                            let icon_rc = RECT {
                                left: (bx - 12.0) as i32,
                                top: (by - 12.0) as i32,
                                right: (bx + 12.0) as i32,
                                bottom: (by + 12.0) as i32,
                            };
                            cv.draw_icon(
                                IconKind::Lock { unlocked: false },
                                icon_rc,
                                if dark { argb(255, 0xC4B5FD) } else { argb(255, 0x7C3AED) },
                                (d as f32 * 1.25) as u32,
                            );

                            // Rounded password input box
                            let in_rc = st.lock_input_box_rect(cw, ch);
                            let in_bg = if dark { argb(255, 0x1A1E26) } else { argb(255, 0xFFFFFF) };
                            let in_brd = if !st.lock_error.is_empty() {
                                argb(220, 0xEF4444)
                            } else if dark {
                                argb(120, 0x94A3B8)
                            } else {
                                argb(140, 0x94A3B8)
                            };
                            cv.fill_round_rect(in_rc, 8.0, in_bg);
                            cv.stroke_round_rect(in_rc, 8.0, in_brd, 1.3);

                            // Modern rounded Unlock button
                            let btn_rc = st.lock_unlock_btn_rect(cw, ch);
                            let (b1, b2) = if st.hover_unlock_btn {
                                (argb(255, 0x6D28D9), argb(255, 0x5B21B6))
                            } else {
                                (argb(255, 0x8B5CF6), argb(255, 0x7C3AED))
                            };
                            cv.fill_round_rect_gradient_v(btn_rc, 8.0, b1, b2);
                        }

                        // Image Strip with rounded bicubic thumbnails + quick delete badge + '+' card
                        if st.is_unlocked && !st.thumbs.is_empty() {
                            let strip = st.thumb_strip_rect(cw, ch);
                            cv.fill_rect(
                                strip.left as f32,
                                strip.top as f32,
                                (strip.right - strip.left) as f32,
                                (strip.bottom - strip.top) as f32,
                                argb(255, hdr_bg),
                            );
                            cv.fill_rect(strip.left as f32, strip.top as f32, (strip.right - strip.left) as f32, 1.0, divider_col);

                            for (idx, thumb) in st.thumbs.iter().enumerate() {
                                let cr = st.thumb_card_rect(cw, ch, idx);
                                if cr.right < strip.left || cr.left > strip.right {
                                    continue;
                                }
                                let is_h = st.hover_thumb == Some(idx);
                                cv.fill_round_rect(
                                    cr,
                                    8.0,
                                    if dark { argb(255, 0x1A1E26) } else { argb(255, 0xFFFFFF) },
                                );
                                let inner = RECT {
                                    left: cr.left + 2,
                                    top: cr.top + 2,
                                    right: cr.right - 2,
                                    bottom: cr.bottom - 2,
                                };
                                cv.draw_hbitmap_rounded(thumb.hbmp, thumb.w, thumb.h, inner, 6.5);
                                cv.stroke_round_rect(
                                    cr,
                                    8.0,
                                    if is_h { argb(255, 0x3B82F6) } else { divider_col },
                                    if is_h { 1.8 } else { 1.0 },
                                );

                                // Quick delete badge on hover
                                if is_h {
                                    let del_rc = st.thumb_del_badge_rect(cr);
                                    let del_h = st.hover_thumb_del == Some(idx);
                                    let dcx = (del_rc.left + del_rc.right) as f32 * 0.5;
                                    let dcy = (del_rc.top + del_rc.bottom) as f32 * 0.5;
                                    let dr = (del_rc.right - del_rc.left) as f32 * 0.5;
                                    cv.fill_circle(
                                        dcx,
                                        dcy,
                                        dr,
                                        if del_h { argb(245, 0xEF4444) } else { argb(190, 0x0F172A) },
                                    );
                                    cv.draw_icon(IconKind::Close, del_rc, argb(255, 0xFFFFFF), (d as f32 * 0.72) as u32);
                                }
                            }

                            // Inline '+' add-image mini card at end of strip
                            let add_rc = st.add_thumb_card_rect(cw, ch);
                            if add_rc.left < strip.right {
                                cv.fill_round_rect(
                                    add_rc,
                                    8.0,
                                    if st.hover_add_thumb { hover_pill } else { argb(12, 0x0F172A) },
                                );
                                cv.stroke_round_rect(add_rc, 8.0, divider_col, 1.2);
                                cv.draw_icon(IconKind::Plus, add_rc, icon_col, d);
                            }
                        }

                        // Subtle bottom-right resize grip dots
                        let grip_rc = RECT {
                            left: cw - ui::scale_px(12, d),
                            top: ch - ui::scale_px(12, d),
                            right: cw - ui::scale_px(4, d),
                            bottom: ch - ui::scale_px(4, d),
                        };
                        cv.draw_icon(
                            IconKind::ResizeGrip,
                            grip_rc,
                            if dark { argb(75, 0xFFFFFF) } else { argb(60, 0x0F172A) },
                            d,
                        );
                    }

                    // Header title / hover tooltip text
                    let mut title_rc = st.title_rect(cw);
                    if st.hover_btn.is_none() && st.category_color.is_some() {
                        title_rc.left += ui::scale_px(13, d);
                    }
                    if title_rc.right > title_rc.left + 8 {
                        let hover_hint = match st.hover_btn {
                            Some(100) => Some("新建便签"),
                            Some(0) => Some(if st.pinned { "取消置顶" } else { "置顶显示" }),
                            Some(1) => Some("插入图片"),
                            Some(2) => Some("配色与透明度"),
                            Some(3) => Some("闹钟提醒"),
                            Some(4) => Some(if st.is_protected { "密码管理" } else { "密码锁定" }),
                            Some(5) => Some("便签管理"),
                            Some(6) => Some("隐藏便签"),
                            _ => None,
                        };
                        let hdr_text = hover_hint
                            .or(st.zoom_hint.as_deref())
                            .unwrap_or(&st.title);
                        let hdr_col = if hover_hint.is_some() || st.zoom_hint.is_some() {
                            muted_fg
                        } else {
                            fg
                        };
                        ui::draw_text_styled(
                            mem,
                            hdr_text,
                            title_rc,
                            hdr_col,
                            font_hdr,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                        );
                    }

                    // Alarm bar text
                    if let Some(alarm_txt) = &st.alarm_text {
                        let ab = st.alarm_bar_rect(cw);
                        ui::draw_text_styled(
                            mem,
                            &format!("⏰ {alarm_txt}  · 点击编辑"),
                            RECT {
                                left: ab.left + ui::scale_px(12, d),
                                top: ab.top,
                                right: ab.right - ui::scale_px(10, d),
                                bottom: ab.bottom,
                            },
                            if dark { 0xFCD34D } else { 0x92400E },
                            font_small,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                        );
                    }

                    // Lock overlay texts & button text
                    if !st.is_unlocked {
                        let top = st.header_h() + st.alarm_bar_h();
                        let body_h = (ch - top).max(140);
                        let cy = top + body_h / 2;
                        let font_title = ui::create_ui_font(11, d, true);

                        ui::draw_text_styled(
                            mem,
                            "已启用密码保护",
                            RECT {
                                left: ui::scale_px(16, d),
                                top: cy - ui::scale_px(32, d),
                                right: cw - ui::scale_px(16, d),
                                bottom: cy - ui::scale_px(8, d),
                            },
                            fg,
                            font_title,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                        ui::draw_text_styled(
                            mem,
                            "输入密码解锁正文与加密图片",
                            RECT {
                                left: ui::scale_px(16, d),
                                top: cy - ui::scale_px(10, d),
                                right: cw - ui::scale_px(16, d),
                                bottom: cy + ui::scale_px(8, d),
                            },
                            muted_fg,
                            font_small,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );

                        let btn_rc = st.lock_unlock_btn_rect(cw, ch);
                        ui::draw_text_styled(
                            mem,
                            "解锁便签",
                            btn_rc,
                            0xFFFFFF,
                            font_hdr,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );

                        if !st.lock_error.is_empty() {
                            ui::draw_text_styled(
                                mem,
                                &st.lock_error,
                                RECT {
                                    left: ui::scale_px(16, d),
                                    top: btn_rc.bottom + ui::scale_px(8, d),
                                    right: cw - ui::scale_px(16, d),
                                    bottom: btn_rc.bottom + ui::scale_px(28, d),
                                },
                                if dark { 0xFCA5A5 } else { 0xDC2626 },
                                font_small,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                            );
                        }
                        let _ = DeleteObject(font_title);
                    }

                    let _ = DeleteObject(font_hdr);
                    let _ = DeleteObject(font_small);
                }

                let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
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
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            let cw = cr.right - cr.left;
            let ch = cr.bottom - cr.top;
            if let Some(st) = get_st(hwnd) {
                if !st.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking_mouse = true;
                }
                let nb = st.hit_header_button(cw, x, y);
                let na = st.alarm_text.is_some() && pt_in(st.alarm_bar_rect(cw), x, y);
                let nu = !st.is_unlocked && pt_in(st.lock_unlock_btn_rect(cw, ch), x, y);
                let mut nt = None;
                let mut ntd = None;
                let mut nadd = false;
                if st.is_unlocked && !st.thumbs.is_empty() && pt_in(st.thumb_strip_rect(cw, ch), x, y) {
                    for idx in 0..st.thumbs.len() {
                        let card = st.thumb_card_rect(cw, ch, idx);
                        if pt_in(card, x, y) {
                            nt = Some(idx);
                            if pt_in(st.thumb_del_badge_rect(card), x, y) {
                                ntd = Some(idx);
                            }
                            break;
                        }
                    }
                    if nt.is_none() && pt_in(st.add_thumb_card_rect(cw, ch), x, y) {
                        nadd = true;
                    }
                }
                if nb != st.hover_btn
                    || na != st.hover_alarm_bar
                    || nt != st.hover_thumb
                    || ntd != st.hover_thumb_del
                    || nadd != st.hover_add_thumb
                    || nu != st.hover_unlock_btn
                {
                    st.hover_btn = nb;
                    st.hover_alarm_bar = na;
                    st.hover_thumb = nt;
                    st.hover_thumb_del = ntd;
                    st.hover_add_thumb = nadd;
                    st.hover_unlock_btn = nu;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(st) = get_st(hwnd) {
                st.tracking_mouse = false;
                if st.hover_btn.is_some()
                    || st.hover_alarm_bar
                    || st.hover_thumb.is_some()
                    || st.hover_thumb_del.is_some()
                    || st.hover_add_thumb
                    || st.hover_unlock_btn
                {
                    st.hover_btn = None;
                    st.hover_alarm_bar = false;
                    st.hover_thumb = None;
                    st.hover_thumb_del = None;
                    st.hover_add_thumb = false;
                    st.hover_unlock_btn = false;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                if let Some(st) = get_st(hwnd) {
                    if st.hover_btn.is_some()
                        || st.hover_alarm_bar
                        || st.hover_thumb.is_some()
                        || st.hover_add_thumb
                        || st.hover_unlock_btn
                    {
                        if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                            SetCursor(cur);
                            return LRESULT(1);
                        }
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            let cw = cr.right - cr.left;
            let ch = cr.bottom - cr.top;

            if let Some(st) = get_st(hwnd) {
                if let Some(btn) = st.hit_header_button(cw, x, y) {
                    handle_header_button_click(hwnd, btn);
                    return LRESULT(0);
                }
                if !st.is_unlocked && pt_in(st.lock_unlock_btn_rect(cw, ch), x, y) {
                    attempt_unlock(hwnd);
                    return LRESULT(0);
                }
                if st.alarm_text.is_some() && pt_in(st.alarm_bar_rect(cw), x, y) {
                    let nid = st.note_id.clone();
                    dialogs::show_alarm_dialog(hwnd, &nid);
                    sync_sticky_from_state(hwnd, false);
                    manager::refresh_manager();
                    return LRESULT(0);
                }
                if st.is_unlocked && !st.thumbs.is_empty() && pt_in(st.thumb_strip_rect(cw, ch), x, y) {
                    for (idx, thumb) in st.thumbs.iter().enumerate() {
                        let card = st.thumb_card_rect(cw, ch, idx);
                        if pt_in(card, x, y) {
                            let nid = st.note_id.clone();
                            let bid = thumb.blob_id.clone();
                            if pt_in(st.thumb_del_badge_rect(card), x, y) {
                                if ui::msg_confirm(hwnd, "删除图片", "确定从此便签中删除这张图片吗？") {
                                    let _ = state::with_app_mut(|a| a.delete_image_from_note(&nid, &bid));
                                    sync_sticky_from_state(hwnd, false);
                                    manager::refresh_manager();
                                }
                            } else {
                                lightbox::open_image_lightbox(hwnd, &nid, &bid);
                            }
                            return LRESULT(0);
                        }
                    }
                    if pt_in(st.add_thumb_card_rect(cw, ch), x, y) {
                        pick_and_add_image(hwnd);
                        return LRESULT(0);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK | WM_NCLBUTTONDBLCLK => {
            let should_rename = if msg == WM_NCLBUTTONDBLCLK {
                wparam.0 == HTCAPTION as usize
            } else {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                get_st(hwnd).map(|st| y < st.header_h()).unwrap_or(false)
            };
            if should_rename {
                if let Some(st) = get_st(hwnd) {
                    let nid = st.note_id.clone();
                    let cur = state::with_app(|a| {
                        a.find_note(&nid).map(|n| n.title.clone()).unwrap_or_default()
                    });
                    if let Some(new_title) = dialogs::show_text_input_dialog(
                        hwnd,
                        "修改便签标题",
                        "请输入便签标题（留空将自动使用正文首行）：",
                        &cur,
                    ) {
                        state::with_app_mut(|a| {
                            if let Some(n) = a.find_note_mut(&nid) {
                                n.title = new_title.trim().to_string();
                                n.updated_at = chrono::Local::now().timestamp();
                                a.dirty = true;
                            }
                        });
                        sync_sticky_from_state(hwnd, false);
                        manager::refresh_manager();
                    }
                }
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_NCRBUTTONUP => {
            if wparam.0 == HTCAPTION as usize {
                show_header_context_menu(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            let cw = cr.right - cr.left;
            let ch = cr.bottom - cr.top;
            if let Some(st) = get_st(hwnd) {
                if st.is_unlocked && !st.thumbs.is_empty() && pt_in(st.thumb_strip_rect(cw, ch), x, y) {
                    for (idx, thumb) in st.thumbs.iter().enumerate() {
                        if pt_in(st.thumb_card_rect(cw, ch, idx), x, y) {
                            show_thumb_context_menu(hwnd, thumb.blob_id.clone());
                            return LRESULT(0);
                        }
                    }
                } else if y < st.header_h() {
                    show_header_context_menu(hwnd);
                    return LRESULT(0);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
            let ctrl = (wparam.0 & 0x0008) != 0
                || (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            if ctrl {
                let step = if delta > 0 { 1 } else if delta < 0 { -1 } else { 0 };
                if step != 0 {
                    adjust_sticky_font_size(hwnd, step);
                }
                return LRESULT(0);
            }
            if let Some(st) = get_st(hwnd) {
                if st.is_unlocked && !st.thumbs.is_empty() {
                    let d = st.dpi;
                    let step = ui::scale_px(85, d);
                    let total_w = (st.thumbs.len() as i32) * step + ui::scale_px(76, d);
                    let mut cr = RECT::default();
                    let _ = GetClientRect(hwnd, &mut cr);
                    let max_scroll = (total_w - (cr.right - cr.left)).max(0);
                    st.thumb_scroll_x =
                        (st.thumb_scroll_x - (delta / 120) * step).clamp(0, max_scroll);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ZOOM_HINT {
                let _ = KillTimer(hwnd, TIMER_ZOOM_HINT);
                if let Some(st) = get_st(hwnd) {
                    st.zoom_hint = None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;

            if id == ID_RICHEDIT && code == EN_CHANGE {
                if let Some(st) = get_st(hwnd) {
                    if !st.suppress_change && st.is_unlocked {
                        let txt = ui::get_window_text(st.edit_hwnd);
                        let nid = st.note_id.clone();
                        state::with_app_mut(|a| a.update_note_content(&nid, txt));
                        let new_title = state::with_app(|a| {
                            a.find_note(&nid)
                                .map(|n| n.display_title())
                                .unwrap_or_default()
                        });
                        if new_title != st.title {
                            st.title = new_title;
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        manager::refresh_manager();
                    }
                }
                return LRESULT(0);
            }

            if let Some(st) = get_st(hwnd) {
                let nid = st.note_id.clone();
                match id {
                    CMD_LOCK_NOW => {
                        state::with_app_mut(|a| a.lock_note(&nid));
                        sync_sticky_from_state(hwnd, true);
                        manager::refresh_manager();
                    }
                    CMD_LOCK_CHANGE => {
                        dialogs::show_change_password_dialog(hwnd, &nid);
                    }
                    CMD_LOCK_REMOVE => {
                        dialogs::show_remove_password_dialog(hwnd, &nid);
                        sync_sticky_from_state(hwnd, true);
                        manager::refresh_manager();
                    }
                    CMD_RENAME_TITLE => {
                        let cur = state::with_app(|a| {
                            a.find_note(&nid).map(|n| n.title.clone()).unwrap_or_default()
                        });
                        if let Some(nt) = dialogs::show_text_input_dialog(
                            hwnd,
                            "修改便签标题",
                            "请输入便签标题（留空将自动使用正文首行）：",
                            &cur,
                        ) {
                            state::with_app_mut(|a| {
                                if let Some(n) = a.find_note_mut(&nid) {
                                    n.title = nt.trim().to_string();
                                    n.updated_at = chrono::Local::now().timestamp();
                                    a.dirty = true;
                                }
                            });
                            sync_sticky_from_state(hwnd, false);
                            manager::refresh_manager();
                        }
                    }
                    CMD_IMG_VIEW => {
                        if let Some(bid) = st.context_thumb_id.clone() {
                            lightbox::open_image_lightbox(hwnd, &nid, &bid);
                        }
                    }
                    CMD_IMG_COPY => {
                        if let Some(bid) = st.context_thumb_id.clone() {
                            match state::with_app(|a| a.load_image_bytes(&nid, &bid)) {
                                Ok(raw) => {
                                    if let Err(e) = clipboard::write_image_to_clipboard(hwnd, &raw) {
                                        ui::msg_error(hwnd, "复制失败", &e);
                                    }
                                }
                                Err(e) => ui::msg_error(hwnd, "读取图片失败", &e),
                            }
                        }
                    }
                    CMD_IMG_SAVE => {
                        if let Some(bid) = st.context_thumb_id.clone() {
                            if let Ok(raw) = state::with_app(|a| a.load_image_bytes(&nid, &bid)) {
                                if let Some(path) =
                                    ui::save_image_file_dialog(hwnd, "mininote_image.png")
                                {
                                    if let Err(e) = std::fs::write(&path, &raw) {
                                        ui::msg_error(hwnd, "保存失败", &e.to_string());
                                    }
                                }
                            }
                        }
                    }
                    CMD_IMG_DELETE => {
                        if let Some(bid) = st.context_thumb_id.clone() {
                            if ui::msg_confirm(hwnd, "删除图片", "确定从此便签中删除这张图片吗？") {
                                let _ = state::with_app_mut(|a| a.delete_image_from_note(&nid, &bid));
                                sync_sticky_from_state(hwnd, false);
                                manager::refresh_manager();
                            }
                        }
                    }
                    x if x >= CMD_MOVE_CAT_BASE && x < CMD_MOVE_CAT_BASE + 100 => {
                        let idx = x - CMD_MOVE_CAT_BASE;
                        let target_cat = state::with_app(|a| {
                            a.vault.categories.get(idx).map(|c| c.id.clone())
                        });
                        if let Some(cid) = target_cat {
                            state::with_app_mut(|a| {
                                if let Some(n) = a.find_note_mut(&nid) {
                                    n.category_id = Some(cid);
                                    n.updated_at = chrono::Local::now().timestamp();
                                    a.dirty = true;
                                }
                            });
                            sync_sticky_from_state(hwnd, false);
                            manager::refresh_manager();
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut StickyWindowState;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let boxed = Box::from_raw(ptr);
                SUBCLASS_OWNER.with(|m| {
                    let mut map = m.borrow_mut();
                    map.remove(&(boxed.edit_hwnd.0 as isize));
                    map.remove(&(boxed.lock_input_hwnd.0 as isize));
                });
                if !boxed.lock_font.0.is_null() {
                    let _ = DeleteObject(boxed.lock_font);
                }
                if !boxed.lock_edit_brush.0.is_null() {
                    let _ = DeleteObject(boxed.lock_edit_brush);
                }
                let nid = boxed.note_id.clone();
                state::with_app_mut(|a| {
                    if a.sticky_windows.get(&nid).copied() == Some(hwnd) {
                        a.sticky_windows.remove(&nid);
                    }
                });
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
