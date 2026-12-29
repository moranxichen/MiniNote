use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Once;
use std::time::{Duration, Instant};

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
    CFE_BOLD, CFE_EFFECTS, CFE_STRIKEOUT, CFE_UNDERLINE, CFM_BOLD, CFM_COLOR, CFM_FACE, CFM_MASK,
    CFM_SIZE, CFM_STRIKEOUT, CFM_UNDERLINE, CHARFORMAT2W, CHARRANGE, EDITSTREAM, EM_EXGETSEL,
    EM_EXLIMITTEXT, EM_EXSETSEL, EM_GETCHARFORMAT, EM_GETPARAFORMAT, EM_SETBKGNDCOLOR,
    EM_SETCHARFORMAT, EM_SETEVENTMASK, EM_SETPARAFORMAT, EM_STREAMIN, EM_STREAMOUT, ENM_CHANGE,
    ENM_SELCHANGE, EN_SELCHANGE, PARAFORMAT2, PARAFORMAT_NUMBERING, PFM_LINESPACING,
    PFM_NUMBERING, PFM_NUMBERINGSTART, PFM_NUMBERINGSTYLE, PFM_OFFSET, PFM_STARTINDENT,
    PFNS_PAREN, PFNS_PERIOD, PFN_ARABIC, PFN_BULLET, PFN_LCLETTER, PFN_LCROMAN, SCF_ALL,
    SCF_DEFAULT, SCF_SELECTION, SF_RTF,
};
use windows::Win32::UI::Controls::{
    EM_LINEFROMCHAR, EM_LINEINDEX, EM_LINELENGTH, EM_LINESCROLL, EM_REPLACESEL, NMHDR,
    WM_MOUSELEAVE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, IsWindowEnabled, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK,
    VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB, VK_V,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, KillTimer, LoadCursorW, MoveWindow, RegisterClassExW, SendMessageW, SetCursor,
    SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, TrackPopupMenu, CREATESTRUCTW, CS_DBLCLKS, CS_DROPSHADOW,
    EN_CHANGE, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_PASSWORD, ES_WANTRETURN,
    GWLP_USERDATA, GWLP_WNDPROC, HMENU, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT,
    HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW,
    IDC_HAND, LWA_ALPHA, MF_SEPARATOR, MF_STRING, MINMAXINFO, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOW, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TPM_TOPALIGN,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY,
    WM_DPICHANGED, WM_DROPFILES, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCRBUTTONUP, WM_NOTIFY, WM_PAINT, WM_PASTE, WM_RBUTTONUP,
    WM_SETCURSOR, WM_SETFONT, WM_SIZE, WM_TIMER, WNDCLASSEXW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_TABSTOP,
    WS_VISIBLE,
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
const TIMER_DOCK_POLL: usize = 11;
const TIMER_DOCK_ANIM: usize = 12;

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
const FMT_BTNS_COUNT: usize = 7;

// Multi-level list twips metrics (1440 twips = 1 inch)
const BASE_LIST_INDENT: i32 = 240;
const LIST_LEVEL_STEP: i32 = 340;
const LIST_HANGING_OFFSET: i32 = 220;
const MAX_LIST_LEVEL: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ListKind {
    #[default]
    None,
    Bullet,
    Numbered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct FormatState {
    bold: bool,
    underline: bool,
    strikeout: bool,
    list_kind: ListKind,
    list_level: u8,
}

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

#[derive(Debug, Clone, Copy)]
struct DockMorphAnim {
    start_rect: RECT,
    target_rect: RECT,
    started_at: Instant,
    duration_ms: f32,
    collapsing: bool,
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
    hover_btn: Option<usize>, // 0..7 right header buttons, 100 = left '+' button
    hover_fmt_btn: Option<usize>, // 0..7 format bar buttons
    hover_alarm_bar: bool,
    hover_thumb: Option<usize>,
    hover_thumb_del: Option<usize>,
    hover_add_thumb: bool,
    hover_unlock_btn: bool,
    fmt_state: FormatState,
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
    docked_right: bool,
    dock_hidden: bool,
    dock_workarea: RECT,
    dock_full_w: i32,
    dock_full_h: i32,
    dock_anchor_y: i32,
    dock_anim: Option<DockMorphAnim>,
    dock_leave_ticks: u32,
    last_typing_at: Option<Instant>,
    in_sizemove: bool,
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
    fn dock_tab_w(&self) -> i32 {
        ui::scale_px(16, self.dpi).max(14)
    }

    fn dock_tab_h(&self) -> i32 {
        ui::scale_px(52, self.dpi).max(44)
    }

    fn dock_idle_alpha(&self) -> u8 {
        self.opacity.min(210)
    }

    fn is_compact_icon(&self) -> bool {
        self.docked_right && self.dock_hidden && self.dock_anim.is_none()
    }

    /// Compact flush right-edge pill tab (16x52 logical px, glued cleanly to wa.right with zero bleed onto adjacent monitors).
    fn dock_icon_rect(&self) -> RECT {
        let tw = self.dock_tab_w();
        let th = self.dock_tab_h();
        let wa = self.dock_workarea;
        let pad_y = ui::scale_px(8, self.dpi);
        let center_y = self.dock_anchor_y + self.dock_full_h / 2;
        let top = (center_y - th / 2).clamp(wa.top + pad_y, (wa.bottom - th - pad_y).max(wa.top + pad_y));
        RECT {
            left: wa.right - tw,
            top,
            right: wa.right,
            bottom: top + th,
        }
    }

    /// Full expanded sticky note anchored flush against the right edge of the monitor.
    fn dock_expanded_rect(&self) -> RECT {
        let wa = self.dock_workarea;
        let pad_y = ui::scale_px(6, self.dpi);
        let w = self.dock_full_w.max(ui::scale_px(252, self.dpi));
        let h = self.dock_full_h.max(ui::scale_px(210, self.dpi));
        let left = (wa.right - w).max(wa.left);
        let top = self
            .dock_anchor_y
            .clamp(wa.top + pad_y, (wa.bottom - h - pad_y).max(wa.top + pad_y));
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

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

    fn format_bar_h(&self) -> i32 {
        if self.is_unlocked {
            ui::scale_px(29, self.dpi)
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

    fn format_bar_rect(&self, client_w: i32) -> RECT {
        let top = self.header_h() + self.alarm_bar_h();
        RECT {
            left: 0,
            top,
            right: client_w,
            bottom: top + self.format_bar_h(),
        }
    }

    /// Format bar buttons: 0=B, 1=U, 2=S | 3=BulletList, 4=NumberList, 5=IndentInc, 6=IndentDec
    fn format_btn_rect(&self, idx: usize) -> RECT {
        let d = self.dpi;
        let bar_top = self.header_h() + self.alarm_bar_h();
        let bw = ui::scale_px(24, d);
        let bh = ui::scale_px(21, d);
        let gap = ui::scale_px(3, d);
        let pad_x = ui::scale_px(10, d);
        let sep_extra = if idx >= 3 { ui::scale_px(9, d) } else { 0 };
        let left = pad_x + (idx as i32) * (bw + gap) + sep_extra;
        let top = bar_top + (self.format_bar_h() - bh) / 2;
        RECT {
            left,
            top,
            right: left + bw,
            bottom: top + bh,
        }
    }

    fn hit_format_button(&self, x: i32, y: i32) -> Option<usize> {
        if !self.is_unlocked {
            return None;
        }
        for i in 0..FMT_BTNS_COUNT {
            if pt_in(self.format_btn_rect(i), x, y) {
                return Some(i);
            }
        }
        None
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
        let left =
            strip.left + pad_x + (self.thumbs.len() as i32) * (card_w + gap) - self.thumb_scroll_x;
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

// ============================================================================
// RichEdit 5.0 RTF Streaming, Text Formatting & Multi-Level List Engine
// ============================================================================

struct RtfInState<'a> {
    bytes: &'a [u8],
    pos: usize,
}

unsafe extern "system" fn rtf_out_cb(
    cookie: usize,
    buff: *mut u8,
    cb: i32,
    pcb: *mut i32,
) -> u32 {
    if cookie == 0 || buff.is_null() || cb <= 0 {
        if !pcb.is_null() {
            *pcb = 0;
        }
        return 0;
    }
    let out = &mut *(cookie as *mut Vec<u8>);
    let slice = std::slice::from_raw_parts(buff, cb as usize);
    out.extend_from_slice(slice);
    if !pcb.is_null() {
        *pcb = cb;
    }
    0
}

unsafe extern "system" fn rtf_in_cb(
    cookie: usize,
    buff: *mut u8,
    cb: i32,
    pcb: *mut i32,
) -> u32 {
    if cookie == 0 || buff.is_null() || cb <= 0 {
        if !pcb.is_null() {
            *pcb = 0;
        }
        return 0;
    }
    let st = &mut *(cookie as *mut RtfInState);
    let rem = st.bytes.len().saturating_sub(st.pos);
    let n = rem.min(cb as usize);
    if n > 0 {
        std::ptr::copy_nonoverlapping(st.bytes.as_ptr().add(st.pos), buff, n);
        st.pos += n;
    }
    if !pcb.is_null() {
        *pcb = n as i32;
    }
    0
}

unsafe fn stream_out_rtf(edit: HWND) -> Option<String> {
    if edit.0.is_null() {
        return None;
    }
    let mut buf: Vec<u8> = Vec::with_capacity(512);
    let mut es = EDITSTREAM {
        dwCookie: &mut buf as *mut Vec<u8> as usize,
        dwError: 0,
        pfnCallback: Some(rtf_out_cb),
    };
    SendMessageW(
        edit,
        EM_STREAMOUT,
        WPARAM(SF_RTF as usize),
        LPARAM(&mut es as *mut _ as isize),
    );
    if es.dwError != 0 || buf.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(&buf).into_owned())
    }
}

unsafe fn stream_in_rtf(edit: HWND, rtf: &str) {
    if edit.0.is_null() {
        return;
    }
    let mut st = RtfInState {
        bytes: rtf.as_bytes(),
        pos: 0,
    };
    let mut es = EDITSTREAM {
        dwCookie: &mut st as *mut RtfInState as usize,
        dwError: 0,
        pfnCallback: Some(rtf_in_cb),
    };
    SendMessageW(
        edit,
        EM_STREAMIN,
        WPARAM(SF_RTF as usize),
        LPARAM(&mut es as *mut _ as isize),
    );
}

fn indent_to_level(dx_start: i32) -> u8 {
    if dx_start <= BASE_LIST_INDENT + LIST_LEVEL_STEP / 2 {
        0
    } else {
        (((dx_start - BASE_LIST_INDENT) + LIST_LEVEL_STEP / 2) / LIST_LEVEL_STEP)
            .clamp(0, MAX_LIST_LEVEL as i32) as u8
    }
}

fn para_list_kind(pf: &PARAFORMAT2) -> ListKind {
    match pf.Base.wNumbering.0 {
        0 => ListKind::None,
        1 => ListKind::Bullet,
        _ => ListKind::Numbered,
    }
}

unsafe fn query_para_format(edit: HWND) -> PARAFORMAT2 {
    let mut pf = PARAFORMAT2::default();
    pf.Base.cbSize = std::mem::size_of::<PARAFORMAT2>() as u32;
    SendMessageW(edit, EM_GETPARAFORMAT, WPARAM(0), LPARAM(&mut pf as *mut _ as isize));
    pf
}

unsafe fn query_format_state(edit: HWND) -> FormatState {
    if edit.0.is_null() {
        return FormatState::default();
    }
    let mut cf = CHARFORMAT2W::default();
    cf.Base.cbSize = std::mem::size_of::<CHARFORMAT2W>() as u32;
    SendMessageW(
        edit,
        EM_GETCHARFORMAT,
        WPARAM(SCF_SELECTION as usize),
        LPARAM(&mut cf as *mut _ as isize),
    );
    let pf = query_para_format(edit);
    let list_kind = para_list_kind(&pf);
    let list_level = if list_kind != ListKind::None {
        indent_to_level(pf.Base.dxStartIndent)
    } else {
        0
    };
    FormatState {
        bold: (cf.Base.dwEffects.0 & CFE_BOLD.0) != 0,
        underline: (cf.Base.dwEffects.0 & CFE_UNDERLINE.0) != 0,
        strikeout: (cf.Base.dwEffects.0 & CFE_STRIKEOUT.0) != 0,
        list_kind,
        list_level,
    }
}

unsafe fn apply_list_paragraph(edit: HWND, kind: ListKind, level: u8) {
    let lvl = level.min(MAX_LIST_LEVEL);
    let mut pf = PARAFORMAT2::default();
    pf.Base.cbSize = std::mem::size_of::<PARAFORMAT2>() as u32;
    pf.bLineSpacingRule = 5;
    pf.dyLineSpacing = 25;

    match kind {
        ListKind::None => {
            pf.Base.dwMask =
                PFM_NUMBERING | PFM_STARTINDENT | PFM_OFFSET | PFM_LINESPACING;
            pf.Base.wNumbering = PARAFORMAT_NUMBERING(0);
            pf.Base.dxStartIndent = 0;
            pf.Base.dxOffset = 0;
        }
        ListKind::Bullet => {
            pf.Base.dwMask =
                PFM_NUMBERING | PFM_STARTINDENT | PFM_OFFSET | PFM_LINESPACING;
            pf.Base.wNumbering = PFN_BULLET;
            pf.Base.dxStartIndent = BASE_LIST_INDENT + (lvl as i32) * LIST_LEVEL_STEP;
            pf.Base.dxOffset = LIST_HANGING_OFFSET;
        }
        ListKind::Numbered => {
            pf.Base.dwMask = PFM_NUMBERING
                | PFM_NUMBERINGSTYLE
                | PFM_NUMBERINGSTART
                | PFM_STARTINDENT
                | PFM_OFFSET
                | PFM_LINESPACING;
            let (num_kind, num_style) = match lvl % 6 {
                0 => (PFN_ARABIC, PFNS_PERIOD),    // 1.
                1 => (PFN_LCLETTER, PFNS_PERIOD),  // a.
                2 => (PFN_LCROMAN, PFNS_PERIOD),   // i.
                3 => (PFN_ARABIC, PFNS_PAREN),     // 1)
                4 => (PFN_LCLETTER, PFNS_PAREN),   // a)
                _ => (PFN_LCROMAN, PFNS_PAREN),    // i)
            };
            pf.Base.wNumbering = num_kind;
            pf.wNumberingStyle = num_style;
            pf.wNumberingStart = 1;
            pf.Base.dxStartIndent = BASE_LIST_INDENT + (lvl as i32) * LIST_LEVEL_STEP;
            pf.Base.dxOffset = LIST_HANGING_OFFSET;
        }
    }

    SendMessageW(edit, EM_SETPARAFORMAT, WPARAM(0), LPARAM(&pf as *const _ as isize));
}

unsafe fn sync_format_state(hwnd: HWND) {
    if let Some(st) = get_st(hwnd) {
        let next = if st.is_unlocked {
            query_format_state(st.edit_hwnd)
        } else {
            FormatState::default()
        };
        if next != st.fmt_state {
            st.fmt_state = next;
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

unsafe fn persist_sticky_body(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    if !st.is_unlocked {
        return;
    }
    let plain = ui::get_window_text(st.edit_hwnd);
    let rtf = stream_out_rtf(st.edit_hwnd);
    let nid = st.note_id.clone();
    state::with_app_mut(|a| a.update_note_content(&nid, plain, rtf));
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

unsafe fn toggle_char_effect(hwnd: HWND, mask: CFM_MASK, effect: CFE_EFFECTS) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    if !st.is_unlocked {
        return;
    }
    let edit = st.edit_hwnd;
    let mut cur = CHARFORMAT2W::default();
    cur.Base.cbSize = std::mem::size_of::<CHARFORMAT2W>() as u32;
    SendMessageW(
        edit,
        EM_GETCHARFORMAT,
        WPARAM(SCF_SELECTION as usize),
        LPARAM(&mut cur as *mut _ as isize),
    );
    let is_on = (cur.Base.dwEffects.0 & effect.0) != 0;

    let mut next = CHARFORMAT2W::default();
    next.Base.cbSize = std::mem::size_of::<CHARFORMAT2W>() as u32;
    next.Base.dwMask = mask;
    next.Base.dwEffects = if is_on { CFE_EFFECTS(0) } else { effect };

    st.suppress_change = true;
    SendMessageW(
        edit,
        EM_SETCHARFORMAT,
        WPARAM(SCF_SELECTION as usize),
        LPARAM(&next as *const _ as isize),
    );
    st.suppress_change = false;

    let _ = SetFocus(edit);
    sync_format_state(hwnd);
    persist_sticky_body(hwnd);
}

unsafe fn toggle_list_kind(hwnd: HWND, target: ListKind) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    if !st.is_unlocked {
        return;
    }
    let edit = st.edit_hwnd;
    let pf = query_para_format(edit);
    let cur_kind = para_list_kind(&pf);
    let cur_lvl = if cur_kind != ListKind::None {
        indent_to_level(pf.Base.dxStartIndent)
    } else if pf.Base.dxStartIndent >= LIST_LEVEL_STEP {
        (pf.Base.dxStartIndent / LIST_LEVEL_STEP).clamp(0, MAX_LIST_LEVEL as i32) as u8
    } else {
        0
    };

    st.suppress_change = true;
    if cur_kind == target {
        apply_list_paragraph(edit, ListKind::None, 0);
    } else {
        apply_list_paragraph(edit, target, cur_lvl);
    }
    st.suppress_change = false;

    let _ = SetFocus(edit);
    sync_format_state(hwnd);
    persist_sticky_body(hwnd);
}

unsafe fn change_indent_level(hwnd: HWND, delta: i32) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    if !st.is_unlocked {
        return;
    }
    let edit = st.edit_hwnd;
    let pf = query_para_format(edit);
    let cur_kind = para_list_kind(&pf);

    st.suppress_change = true;
    if cur_kind != ListKind::None {
        let cur_lvl = indent_to_level(pf.Base.dxStartIndent) as i32;
        if delta < 0 && cur_lvl == 0 {
            apply_list_paragraph(edit, ListKind::None, 0);
        } else {
            let next_lvl = (cur_lvl + delta).clamp(0, MAX_LIST_LEVEL as i32) as u8;
            apply_list_paragraph(edit, cur_kind, next_lvl);
        }
    } else {
        let mut next_pf = PARAFORMAT2::default();
        next_pf.Base.cbSize = std::mem::size_of::<PARAFORMAT2>() as u32;
        next_pf.Base.dwMask = PFM_STARTINDENT | PFM_OFFSET;
        next_pf.Base.dxStartIndent =
            (pf.Base.dxStartIndent + delta * LIST_LEVEL_STEP).clamp(0, LIST_LEVEL_STEP * 6);
        next_pf.Base.dxOffset = 0;
        SendMessageW(
            edit,
            EM_SETPARAFORMAT,
            WPARAM(0),
            LPARAM(&next_pf as *const _ as isize),
        );
    }
    st.suppress_change = false;

    let _ = SetFocus(edit);
    sync_format_state(hwnd);
    persist_sticky_body(hwnd);
}

unsafe fn handle_format_button_click(hwnd: HWND, idx: usize) {
    match idx {
        0 => toggle_char_effect(hwnd, CFM_BOLD, CFE_BOLD),
        1 => toggle_char_effect(hwnd, CFM_UNDERLINE, CFE_UNDERLINE),
        2 => toggle_char_effect(hwnd, CFM_STRIKEOUT, CFE_STRIKEOUT),
        3 => toggle_list_kind(hwnd, ListKind::Bullet),
        4 => toggle_list_kind(hwnd, ListKind::Numbered),
        5 => change_indent_level(hwnd, 1),
        6 => change_indent_level(hwnd, -1),
        _ => {}
    }
}

// ============================================================================
// macOS Dock-Style Right-Edge Icon Morph & Spring Animation
// ============================================================================

#[inline]
fn lerp_i32(a: i32, b: i32, t: f32) -> i32 {
    (a as f32 + (b - a) as f32 * t).round() as i32
}

/// Smooth macOS-like easing: crisp quintic ease-out on expand, silky cubic ease-in-out on collapse.
fn dock_ease(t: f32, collapsing: bool) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if collapsing {
        // Silky cubic ease-in-out into compact icon
        if t < 0.5 {
            4.0 * t * t * t
        } else {
            1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
        }
    } else {
        // Snappy macOS Dock-style quintic ease-out bloom
        1.0 - (1.0 - t).powi(4)
    }
}

unsafe fn set_children_visible_for_state(st: &StickyWindowState, show: bool) {
    if !show {
        let _ = ShowWindow(st.edit_hwnd, SW_HIDE);
        let _ = ShowWindow(st.lock_input_hwnd, SW_HIDE);
    } else if st.is_unlocked {
        let _ = ShowWindow(st.lock_input_hwnd, SW_HIDE);
        let _ = ShowWindow(st.edit_hwnd, SW_SHOW);
    } else {
        let _ = ShowWindow(st.edit_hwnd, SW_HIDE);
        let _ = ShowWindow(st.lock_input_hwnd, SW_SHOW);
    }
}

unsafe fn start_dock_morph(hwnd: HWND, target_rect: RECT, collapsing: bool) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    let mut cur = RECT::default();
    if GetWindowRect(hwnd, &mut cur).is_err() {
        return;
    }

    // Hide child RichEdit/Input during morph so there is ZERO text reflow flicker at 100fps!
    set_children_visible_for_state(st, false);

    st.dock_hidden = collapsing;
    st.dock_leave_ticks = 0;
    st.dock_anim = Some(DockMorphAnim {
        start_rect: cur,
        target_rect,
        started_at: Instant::now(),
        duration_ms: if collapsing { 230.0 } else { 210.0 },
        collapsing,
    });
    // 10ms timer gives silky ~100fps wall-clock interpolated morph on 60/120/144Hz monitors
    SetTimer(hwnd, TIMER_DOCK_ANIM, 10, None);
    let _ = InvalidateRect(hwnd, None, false);
}

unsafe fn expand_docked_sticky(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    if !st.docked_right {
        return;
    }
    let already_expanding = st
        .dock_anim
        .map(|a| !a.collapsing)
        .unwrap_or(false);
    if !st.dock_hidden && !already_expanding {
        return;
    }
    if already_expanding {
        return;
    }
    let target = st.dock_expanded_rect();
    start_dock_morph(hwnd, target, false);
}

unsafe fn hide_docked_sticky(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    if !st.docked_right {
        return;
    }
    let already_collapsing = st.dock_anim.map(|a| a.collapsing).unwrap_or(false);
    if (st.dock_hidden && st.dock_anim.is_none()) || already_collapsing {
        return;
    }
    // Capture latest expanded geometry right before collapsing so manual resizes are preserved!
    if !st.dock_hidden && st.dock_anim.is_none() {
        let mut wr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_ok() {
            let w = wr.right - wr.left;
            let h = wr.bottom - wr.top;
            if w >= 200 && h >= 160 {
                st.dock_full_w = w;
                st.dock_full_h = h;
                st.dock_anchor_y = wr.top;
            }
        }
    }
    let target = st.dock_icon_rect();
    start_dock_morph(hwnd, target, true);
}

unsafe fn step_dock_animation(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        let _ = KillTimer(hwnd, TIMER_DOCK_ANIM);
        return;
    };
    let Some(anim) = st.dock_anim else {
        let _ = KillTimer(hwnd, TIMER_DOCK_ANIM);
        return;
    };

    let elapsed_ms = anim.started_at.elapsed().as_secs_f32() * 1000.0;
    let raw_t = (elapsed_ms / anim.duration_ms).clamp(0.0, 1.0);
    let e = dock_ease(raw_t, anim.collapsing);

    let x = lerp_i32(anim.start_rect.left, anim.target_rect.left, e);
    let y = lerp_i32(anim.start_rect.top, anim.target_rect.top, e);
    let r = lerp_i32(anim.start_rect.right, anim.target_rect.right, e);
    let b = lerp_i32(anim.start_rect.bottom, anim.target_rect.bottom, e);
    let w = (r - x).max(12);
    let h = (b - y).max(32);

    // Smooth opacity glide synchronized with the morph animation
    let idle_a = st.dock_idle_alpha() as i32;
    let full_a = st.opacity as i32;
    let cur_a = if anim.collapsing {
        lerp_i32(full_a, idle_a, e)
    } else {
        lerp_i32(idle_a, full_a, e)
    }
    .clamp(77, 255) as u8;
    apply_sticky_opacity(hwnd, cur_a);

    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        x,
        y,
        w,
        h,
        SWP_NOACTIVATE,
    );

    if raw_t >= 1.0 {
        st.dock_anim = None;
        let _ = KillTimer(hwnd, TIMER_DOCK_ANIM);
        if anim.collapsing {
            apply_sticky_opacity(hwnd, st.dock_idle_alpha());
        } else {
            apply_sticky_opacity(hwnd, st.opacity);
            layout_children(hwnd);
            set_children_visible_for_state(st, true);
        }
    }
    let _ = InvalidateRect(hwnd, None, false);
}

unsafe fn poll_dock_hover(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    if !st.docked_right || st.in_sizemove {
        return;
    }
    let mut wr = RECT::default();
    if GetWindowRect(hwnd, &mut wr).is_err() {
        return;
    }
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_err() {
        return;
    }

    let wa = st.dock_workarea;

    if st.dock_hidden {
        // Trigger smooth bloom as soon as cursor touches the compact 46x46 icon pill (or right edge beside it)
        let pad = ui::scale_px(8, st.dpi);
        let hit_icon = pt.x >= wr.left - pad
            && pt.x <= wa.right + 4
            && pt.y >= wr.top - pad
            && pt.y <= wr.bottom + pad;
        if hit_icon {
            expand_docked_sticky(hwnd);
        }
    } else if st.dock_anim.is_none() {
        // Stay open while cursor is inside/near note, style popup is open, modal dialog is open,
        // or user typed within the last 3s while focused!
        let margin = ui::scale_px(16, st.dpi);
        let inside_cursor = pt.x >= wr.left - margin
            && pt.x <= wa.right + 8
            && pt.y >= wr.top - margin
            && pt.y <= wr.bottom + margin;
        let popup_open = state::with_app(|a| a.style_popup_hwnd.is_some());
        let modal_open = !IsWindowEnabled(hwnd).as_bool();
        let recently_typing = GetForegroundWindow() == hwnd
            && st
                .last_typing_at
                .map(|t| t.elapsed() < Duration::from_secs(3))
                .unwrap_or(false);

        if inside_cursor || popup_open || modal_open || recently_typing {
            st.dock_leave_ticks = 0;
        } else {
            st.dock_leave_ticks = st.dock_leave_ticks.saturating_add(1);
            // ~280ms smooth grace delay before morphing back into compact icon
            if st.dock_leave_ticks >= 4 {
                hide_docked_sticky(hwnd);
            }
        }
    }
}

// ============================================================================
// Sticky Window Public Lifecycle API
// ============================================================================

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
            expand_docked_sticky(hwnd);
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
            .map(|n| (n.x, n.y, n.width, n.height, n.opacity, n.pinned, n.docked_right))
    });

    let Some((x, y, w, h, opacity, pinned, docked_right)) = snapshot else {
        return;
    };

    let (cx, cy, cw, ch) = ui::clamp_window_to_workarea(x, y, w, h);
    let wa = ui::workarea_for_point(cx + cw / 2, cy + ch / 2);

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
            hover_fmt_btn: None,
            hover_alarm_bar: false,
            hover_thumb: None,
            hover_thumb_del: None,
            hover_add_thumb: false,
            hover_unlock_btn: false,
            fmt_state: FormatState::default(),
            thumbs: Vec::new(),
            thumb_scroll_x: 0,
            context_thumb_id: None,
            color: 0xFFF6CC,
            opacity,
            font_size: 10,
            font_family: "Microsoft YaHei UI".to_string(),
            zoom_hint: None,
            pinned,
            docked_right,
            dock_hidden: docked_right,
            dock_workarea: wa,
            dock_full_w: cw,
            dock_full_h: ch,
            dock_anchor_y: cy,
            dock_anim: None,
            dock_leave_ticks: 0,
            last_typing_at: None,
            in_sizemove: false,
            is_protected: false,
            is_unlocked: true,
            title: String::new(),
            alarm_text: None,
            category_color: None,
        });
        let raw = Box::into_raw(st);

        let mut ex_style = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
        if pinned || docked_right {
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
        if docked_right {
            if let Some(st) = get_st(hwnd) {
                set_children_visible_for_state(st, false);
                let ir = st.dock_icon_rect();
                apply_sticky_opacity(hwnd, st.dock_idle_alpha());
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    ir.left,
                    ir.top,
                    ir.right - ir.left,
                    ir.bottom - ir.top,
                    SWP_NOACTIVATE,
                );
            }
            SetTimer(hwnd, TIMER_DOCK_POLL, 60, None);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        if !docked_right {
            let _ = SetForegroundWindow(hwnd);
        }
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
        if pinned || st.docked_right {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        },
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );

    let edit_bg = if is_dark_color(color) { 0x1A1E26 } else { 0xFFFFFF };
    let old_br = st.lock_edit_brush;
    st.lock_edit_brush = CreateSolidBrush(ui::rgb_to_colorref(edit_bg));
    if !old_br.0.is_null() {
        let _ = DeleteObject(old_br);
    }

    let suppress_show_children = st.docked_right && (st.dock_hidden || st.dock_anim.is_some());
    if is_unlocked {
        st.lock_error.clear();
        let _ = ShowWindow(st.lock_input_hwnd, SW_HIDE);
        let _ = SetWindowTextW(st.lock_input_hwnd, w!(""));
        if !suppress_show_children {
            let _ = ShowWindow(st.edit_hwnd, SW_SHOW);
        } else {
            let _ = ShowWindow(st.edit_hwnd, SW_HIDE);
        }

        st.suppress_change = true;
        if let Some((content, rich_rtf, images)) = body {
            let loaded_fresh = reload_text || !was_unlocked;
            if loaded_fresh {
                if let Some(rtf) = rich_rtf.as_deref().filter(|s| !s.trim().is_empty()) {
                    stream_in_rtf(st.edit_hwnd, rtf);
                } else {
                    let wtxt = ui::to_wide(&content);
                    let _ = SetWindowTextW(st.edit_hwnd, PCWSTR(wtxt.as_ptr()));
                    apply_document_line_spacing(st.edit_hwnd);
                }
            }
            apply_richedit_style(st.edit_hwnd, color, font_size, &st.font_family);
            sync_thumbnails(st, &images);
        } else {
            apply_richedit_style(st.edit_hwnd, color, font_size, &st.font_family);
        }
        st.suppress_change = false;
        st.fmt_state = query_format_state(st.edit_hwnd);
    } else {
        st.suppress_change = true;
        let _ = SetWindowTextW(st.edit_hwnd, w!(""));
        st.suppress_change = false;
        st.thumbs.clear();
        st.thumb_scroll_x = 0;
        st.fmt_state = FormatState::default();

        let _ = ShowWindow(st.edit_hwnd, SW_HIDE);
        if !suppress_show_children {
            let _ = ShowWindow(st.lock_input_hwnd, SW_SHOW);
        } else {
            let _ = ShowWindow(st.lock_input_hwnd, SW_HIDE);
        }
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

/// Applies note background, text color, font family, and font size WITHOUT clobbering Bold/Underline/Strikeout or Lists.
unsafe fn apply_richedit_style(
    edit: HWND,
    bg_rgb: u32,
    font_size_pt: u16,
    font_family: &str,
) {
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
    // Intentionally ONLY CFM_COLOR | CFM_FACE | CFM_SIZE so Bold / Underline / Strikeout remain intact!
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
}

unsafe fn apply_document_line_spacing(edit: HWND) {
    if edit.0.is_null() {
        return;
    }
    let mut old_sel = CHARRANGE::default();
    SendMessageW(edit, EM_EXGETSEL, WPARAM(0), LPARAM(&mut old_sel as *mut _ as isize));

    let all = CHARRANGE { cpMin: 0, cpMax: -1 };
    SendMessageW(edit, EM_EXSETSEL, WPARAM(0), LPARAM(&all as *const _ as isize));

    let mut pf = PARAFORMAT2::default();
    pf.Base.cbSize = std::mem::size_of::<PARAFORMAT2>() as u32;
    pf.Base.dwMask = PFM_LINESPACING;
    pf.bLineSpacingRule = 5;
    pf.dyLineSpacing = 25;
    SendMessageW(edit, EM_SETPARAFORMAT, WPARAM(0), LPARAM(&pf as *const _ as isize));

    SendMessageW(edit, EM_EXSETSEL, WPARAM(0), LPARAM(&old_sel as *const _ as isize));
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

    let top = st.header_h() + st.alarm_bar_h() + st.format_bar_h();
    let bottom = (ch - st.thumb_strip_h() - ui::scale_px(10, d)).max(top + 20);
    let pad_x = ui::scale_px(14, d);
    let pad_top = ui::scale_px(8, d);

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
            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let vk = wparam.0 as u16;

            // Formatting shortcuts
            if ctrl && !shift && vk == b'B' as u16 {
                toggle_char_effect(owner_sticky, CFM_BOLD, CFE_BOLD);
                return LRESULT(0);
            }
            if ctrl && !shift && vk == b'U' as u16 {
                toggle_char_effect(owner_sticky, CFM_UNDERLINE, CFE_UNDERLINE);
                return LRESULT(0);
            }
            if ctrl && ((shift && vk == b'X' as u16) || (!shift && vk == b'D' as u16)) {
                toggle_char_effect(owner_sticky, CFM_STRIKEOUT, CFE_STRIKEOUT);
                return LRESULT(0);
            }
            if ctrl && shift && (vk == b'L' as u16 || vk == b'8' as u16) {
                toggle_list_kind(owner_sticky, ListKind::Bullet);
                return LRESULT(0);
            }
            if ctrl && shift && vk == b'7' as u16 {
                toggle_list_kind(owner_sticky, ListKind::Numbered);
                return LRESULT(0);
            }

            // Tab / Shift+Tab for multi-level list nesting & indentation
            if !ctrl && vk == VK_TAB.0 {
                let pf = query_para_format(hwnd);
                let in_list = para_list_kind(&pf) != ListKind::None;
                let mut sel = CHARRANGE::default();
                SendMessageW(hwnd, EM_EXGETSEL, WPARAM(0), LPARAM(&mut sel as *mut _ as isize));
                let line_idx = SendMessageW(hwnd, EM_LINEFROMCHAR, WPARAM(sel.cpMin as usize), LPARAM(0)).0;
                let line_start = SendMessageW(hwnd, EM_LINEINDEX, WPARAM(line_idx as usize), LPARAM(0)).0 as i32;

                if in_list || shift || sel.cpMin != sel.cpMax || sel.cpMin == line_start {
                    change_indent_level(owner_sticky, if shift { -1 } else { 1 });
                    return LRESULT(0);
                }
            }

            // Enter on an empty list item: outdent 1 level, or exit list if at level 0
            if !ctrl && !shift && vk == VK_RETURN.0 {
                let pf = query_para_format(hwnd);
                if para_list_kind(&pf) != ListKind::None {
                    let mut sel = CHARRANGE::default();
                    SendMessageW(hwnd, EM_EXGETSEL, WPARAM(0), LPARAM(&mut sel as *mut _ as isize));
                    if sel.cpMin == sel.cpMax {
                        let line_idx = SendMessageW(
                            hwnd,
                            EM_LINEFROMCHAR,
                            WPARAM(sel.cpMin as usize),
                            LPARAM(0),
                        )
                        .0;
                        let line_start = SendMessageW(
                            hwnd,
                            EM_LINEINDEX,
                            WPARAM(line_idx as usize),
                            LPARAM(0),
                        )
                        .0;
                        let line_len = SendMessageW(
                            hwnd,
                            EM_LINELENGTH,
                            WPARAM(line_start as usize),
                            LPARAM(0),
                        )
                        .0;
                        if line_len == 0 {
                            change_indent_level(owner_sticky, -1);
                            return LRESULT(0);
                        }
                    }
                }
            }

            // Backspace at column 0 of a list item: outdent 1 level or exit list
            if !ctrl && !shift && vk == VK_BACK.0 {
                let pf = query_para_format(hwnd);
                if para_list_kind(&pf) != ListKind::None {
                    let mut sel = CHARRANGE::default();
                    SendMessageW(hwnd, EM_EXGETSEL, WPARAM(0), LPARAM(&mut sel as *mut _ as isize));
                    if sel.cpMin == sel.cpMax {
                        let line_idx = SendMessageW(
                            hwnd,
                            EM_LINEFROMCHAR,
                            WPARAM(sel.cpMin as usize),
                            LPARAM(0),
                        )
                        .0;
                        let line_start = SendMessageW(
                            hwnd,
                            EM_LINEINDEX,
                            WPARAM(line_idx as usize),
                            LPARAM(0),
                        )
                        .0 as i32;
                        if sel.cpMin == line_start {
                            change_indent_level(owner_sticky, -1);
                            return LRESULT(0);
                        }
                    }
                }
            }

            // Escape inside a right-docked note tucks it neatly back into the edge!
            if !ctrl && !shift && vk == VK_ESCAPE.0 {
                if let Some(st) = get_st(owner_sticky) {
                    if st.docked_right && !st.dock_hidden {
                        let _ = SetFocus(HWND::default());
                        hide_docked_sticky(owner_sticky);
                        return LRESULT(0);
                    }
                }
            }

            // Paste image or clean text
            if ctrl && !shift && vk == VK_V.0 {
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
                let _ = TrackPopupMenu(
                    menu,
                    TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON,
                    pt.x,
                    pt.y,
                    0,
                    hwnd,
                    None,
                );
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
            .map(|c| {
                (
                    c.id.clone(),
                    c.name.clone(),
                    cur.as_deref() == Some(c.id.as_str()),
                )
            })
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
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_MOVE_CAT_BASE + idx,
            PCWSTR(wlbl.as_ptr()),
        );
    }
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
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
    let _ = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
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
                SendMessageW(
                    edit,
                    EM_SETEVENTMASK,
                    WPARAM(0),
                    LPARAM((ENM_CHANGE | ENM_SELCHANGE) as isize),
                );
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
        WM_NOTIFY => {
            if lparam.0 != 0 {
                let hdr = &*(lparam.0 as *const NMHDR);
                if hdr.idFrom == ID_RICHEDIT && hdr.code == EN_SELCHANGE {
                    sync_format_state(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            if let Some(st) = get_st(hwnd) {
                let child = HWND(lparam.0 as *mut _);
                if child == st.lock_input_hwnd {
                    let hdc = HDC(wparam.0 as *mut _);
                    let dark = is_dark_color(st.color);
                    SetBkColor(
                        hdc,
                        ui::rgb_to_colorref(if dark { 0x1A1E26 } else { 0xFFFFFF }),
                    );
                    SetTextColor(
                        hdc,
                        ui::rgb_to_colorref(if dark { 0xF1F5F9 } else { 0x0F172A }),
                    );
                    return LRESULT(st.lock_edit_brush.0 as isize);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let d = ui::window_dpi(hwnd);
            let compact_allowed = get_st(hwnd)
                .map(|st| st.docked_right && (st.dock_hidden || st.dock_anim.is_some()))
                .unwrap_or(false);
            if compact_allowed {
                mmi.ptMinTrackSize.x = 12;
                mmi.ptMinTrackSize.y = 32;
            } else {
                mmi.ptMinTrackSize.x = ui::scale_px(252, d);
                mmi.ptMinTrackSize.y = ui::scale_px(210, d);
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            if let Some(st) = get_st(hwnd) {
                if st.is_compact_icon() || st.dock_anim.is_some() {
                    return LRESULT(HTCLIENT as isize);
                }
            }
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
                    && st
                        .hit_header_button(cr.right - cr.left, pt.x, pt.y)
                        .is_none()
                {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_SIZE => {
            let skip_layout = get_st(hwnd)
                .map(|st| st.is_compact_icon() || st.dock_anim.is_some())
                .unwrap_or(false);
            if !skip_layout {
                layout_children(hwnd);
            }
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
        WM_ENTERSIZEMOVE => {
            if let Some(st) = get_st(hwnd) {
                st.in_sizemove = true;
                st.dock_anim = None;
                let _ = KillTimer(hwnd, TIMER_DOCK_ANIM);
            }
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            if let Some(st) = get_st(hwnd) {
                st.in_sizemove = false;
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                let w = (wr.right - wr.left).max(ui::scale_px(252, st.dpi));
                let h = (wr.bottom - wr.top).max(ui::scale_px(210, st.dpi));
                let wa = ui::workarea_for_point(wr.left + w / 2, wr.top + h / 2);
                let snap_thresh = ui::scale_px(24, st.dpi);
                let nid = st.note_id.clone();

                if wr.right >= wa.right - snap_thresh {
                    // Snap flush to right edge and activate macOS Dock-style auto-shrink tab!
                    let pad_y = ui::scale_px(6, st.dpi);
                    let docked_x = (wa.right - w).max(wa.left);
                    let docked_y = wr.top.clamp(wa.top + pad_y, (wa.bottom - h - pad_y).max(wa.top + pad_y));
                    let newly_docked = !st.docked_right;
                    st.docked_right = true;
                    st.dock_hidden = false;
                    st.dock_workarea = wa;
                    st.dock_full_w = w;
                    st.dock_full_h = h;
                    st.dock_anchor_y = docked_y;
                    st.dock_leave_ticks = 0;

                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        docked_x,
                        docked_y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    SetTimer(hwnd, TIMER_DOCK_POLL, 60, None);

                    state::with_app_mut(|a| {
                        if let Some(n) = a.find_note_mut(&nid) {
                            n.x = docked_x;
                            n.y = docked_y;
                            n.width = w;
                            n.height = h;
                            n.docked_right = true;
                            a.dirty = true;
                        }
                    });
                    if newly_docked {
                        st.zoom_hint = Some("已贴边吸附 · 移开自动收起".to_string());
                        SetTimer(hwnd, TIMER_ZOOM_HINT, 1800, None);
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                } else {
                    let was_docked = st.docked_right;
                    if was_docked {
                        st.docked_right = false;
                        st.dock_hidden = false;
                        st.dock_anim = None;
                        let _ = KillTimer(hwnd, TIMER_DOCK_POLL);
                        let _ = KillTimer(hwnd, TIMER_DOCK_ANIM);
                        let _ = SetWindowPos(
                            hwnd,
                            if st.pinned { HWND_TOPMOST } else { HWND_NOTOPMOST },
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                        st.zoom_hint = Some("已取消右侧吸附".to_string());
                        SetTimer(hwnd, TIMER_ZOOM_HINT, 1200, None);
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    state::with_app_mut(|a| {
                        if let Some(n) = a.find_note_mut(&nid) {
                            n.x = wr.left;
                            n.y = wr.top;
                            n.width = w;
                            n.height = h;
                            n.docked_right = false;
                            a.dirty = true;
                        }
                    });
                }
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

                    // Ultra-clean Flush Right-Edge Icon Tab & Mid-Morph Render!
                    if st.is_compact_icon()
                        || (st.dock_anim.is_some()
                            && (cw < ui::scale_px(180, d) || ch < ui::scale_px(140, d)))
                    {
                        ui::fill_solid_rect(mem, rc, accent);
                        if let Some(cv) = Canvas::from_hdc(mem) {
                            let s = (d as f32 / 96.0).max(1.0);
                            if cw <= ui::scale_px(30, d) {
                                // Compact flush right-edge tab (16x52): vibrant accent pill + crisp white chevron/indicator
                                cv.fill_round_rect_gradient_v(
                                    RECT {
                                        left: 0,
                                        top: 0,
                                        right: cw + ui::scale_px(8, d),
                                        bottom: ch,
                                    },
                                    8.0 * s,
                                    argb(255, accent),
                                    argb(255, border_tint(accent)),
                                );
                                // Subtle left highlight edge
                                cv.fill_rect(0.0, 4.0 * s, 1.5, ch as f32 - 8.0 * s, argb(95, 0xFFFFFF));

                                // Crisp left-pointing chevron '‹' centered on the flush tab
                                let cx = cw as f32 * 0.52;
                                let cy = ch as f32 * 0.5;
                                let chev = [
                                    windows::Win32::Graphics::GdiPlus::PointF {
                                        X: cx + 2.2 * s,
                                        Y: cy - 4.8 * s,
                                    },
                                    windows::Win32::Graphics::GdiPlus::PointF {
                                        X: cx - 2.4 * s,
                                        Y: cy,
                                    },
                                    windows::Win32::Graphics::GdiPlus::PointF {
                                        X: cx + 2.2 * s,
                                        Y: cy + 4.8 * s,
                                    },
                                ];
                                cv.draw_lines(&chev, argb(235, 0xFFFFFF), (1.7 * s).max(1.4));

                                // Status micro-dot at top of tab (violet if locked, bright amber if alarm set)
                                if !st.is_unlocked {
                                    cv.fill_circle(cw as f32 * 0.52, 9.5 * s, 2.5 * s, argb(245, 0xFFFFFF));
                                } else if st.alarm_text.is_some() {
                                    cv.fill_circle(cw as f32 * 0.52, 9.5 * s, 2.5 * s, argb(255, 0xFEF08A));
                                }
                            } else {
                                // Mid-morph smooth note silhouette bridging 16x52 <-> full note seamlessly
                                cv.fill_round_rect_gradient_v(
                                    rc,
                                    9.0,
                                    argb(255, st.color),
                                    argb(255, hdr_bg),
                                );
                                cv.fill_rect(0.0, 0.0, cw as f32, st.accent_h() as f32, argb(255, accent));
                                cv.stroke_round_rect(rc, 9.0, argb(150, accent), 1.3);
                            }
                        }

                        let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
                        SelectObject(mem, old);
                        let _ = DeleteObject(bmp);
                        let _ = DeleteDC(mem);
                        let _ = EndPaint(hwnd, &ps);
                        return LRESULT(0);
                    }

                    let fg = if dark { 0xF1F5F9 } else { 0x1E2530 };
                    let muted_fg = if dark { 0x94A3B8 } else { 0x64748B };
                    let icon_col = if dark {
                        argb(215, 0xE2E8F0)
                    } else {
                        argb(190, 0x334155)
                    };
                    let hover_pill = if dark {
                        argb(38, 0xFFFFFF)
                    } else {
                        argb(24, 0x0F172A)
                    };
                    let active_fmt_pill = if dark {
                        argb(64, accent)
                    } else {
                        argb(46, accent)
                    };
                    let divider_col = if dark {
                        argb(32, 0xFFFFFF)
                    } else {
                        argb(22, 0x0F172A)
                    };

                    ui::fill_solid_rect(mem, rc, st.color);

                    let font_hdr = ui::create_ui_font_semibold(9, d);
                    let font_small = ui::create_ui_font(8, d, false);
                    let font_fmt_b = ui::create_ui_font(9, d, true);
                    let font_fmt_reg = ui::create_ui_font_semibold(9, d);

                    if let Some(cv) = Canvas::from_hdc(mem) {
                        // Top Header + 3px accent strip
                        cv.fill_rect(0.0, 0.0, cw as f32, st.header_h() as f32, argb(255, hdr_bg));
                        cv.fill_rect(0.0, 0.0, cw as f32, st.accent_h() as f32, argb(255, accent));
                        cv.fill_rect(
                            0.0,
                            (st.header_h() - 1) as f32,
                            cw as f32,
                            1.0,
                            divider_col,
                        );

                        // Left '+' button
                        let plus = st.plus_btn_rect();
                        if st.hover_btn == Some(100) {
                            cv.fill_round_rect(plus, 6.0, hover_pill);
                        }
                        cv.draw_icon(IconKind::Plus, plus, icon_col, d);

                        // Category dot
                        let title_rc = st.title_rect(cw);
                        if st.hover_btn.is_none()
                            && st.hover_fmt_btn.is_none()
                            && st.zoom_hint.is_none()
                        {
                            if let Some(cat_col) = st.category_color {
                                let rad = ui::scale_px(4, d) as f32;
                                let cy = (title_rc.top + title_rc.bottom) as f32 * 0.5;
                                cv.fill_circle(
                                    title_rc.left as f32 + rad,
                                    cy,
                                    rad,
                                    argb(255, cat_col),
                                );
                            }
                        }

                        // Right header icon buttons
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
                                    if dark {
                                        argb(255, 0xFCD34D)
                                    } else {
                                        argb(255, 0xD97706)
                                    }
                                }
                                4 if st.is_protected => {
                                    if st.is_unlocked {
                                        if dark {
                                            argb(255, 0x34D399)
                                        } else {
                                            argb(255, 0x059669)
                                        }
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
                                3 => IconKind::Bell {
                                    active: st.alarm_text.is_some(),
                                },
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
                                argb(54, 0xF59E0B)
                            } else {
                                argb(32, 0xF59E0B)
                            };
                            cv.fill_rect(
                                ab.left as f32,
                                ab.top as f32,
                                (ab.right - ab.left) as f32,
                                (ab.bottom - ab.top) as f32,
                                ab_bg,
                            );
                            cv.fill_rect(
                                ab.left as f32,
                                (ab.bottom - 1) as f32,
                                (ab.right - ab.left) as f32,
                                1.0,
                                divider_col,
                            );
                        }

                        // Compact Rich Formatting Bar at top row of content area!
                        if st.is_unlocked {
                            let fb = st.format_bar_rect(cw);
                            // Ultra-subtle tint blending cleanly into note paper
                            cv.fill_rect(
                                fb.left as f32,
                                fb.top as f32,
                                (fb.right - fb.left) as f32,
                                (fb.bottom - fb.top) as f32,
                                if dark {
                                    argb(14, 0xFFFFFF)
                                } else {
                                    argb(10, 0x0F172A)
                                },
                            );
                            cv.fill_rect(
                                ui::scale_px(10, d) as f32,
                                (fb.bottom - 1) as f32,
                                (cw - ui::scale_px(20, d)) as f32,
                                1.0,
                                divider_col,
                            );

                            // Vertical group separator between B/U/S and List buttons
                            let b2 = st.format_btn_rect(2);
                            let sep_x = (b2.right + ui::scale_px(5, d)) as f32;
                            cv.fill_rect(
                                sep_x,
                                (fb.top + ui::scale_px(6, d)) as f32,
                                1.0,
                                (fb.bottom - fb.top - ui::scale_px(12, d)) as f32,
                                divider_col,
                            );

                            for idx in 0..FMT_BTNS_COUNT {
                                let br = st.format_btn_rect(idx);
                                if br.right > cw - ui::scale_px(6, d) {
                                    break;
                                }
                                let active = match idx {
                                    0 => st.fmt_state.bold,
                                    1 => st.fmt_state.underline,
                                    2 => st.fmt_state.strikeout,
                                    3 => st.fmt_state.list_kind == ListKind::Bullet,
                                    4 => st.fmt_state.list_kind == ListKind::Numbered,
                                    _ => false,
                                };
                                let hovered = st.hover_fmt_btn == Some(idx);

                                if active {
                                    cv.fill_round_rect(br, 5.0, active_fmt_pill);
                                    cv.stroke_round_rect(br, 5.0, argb(120, accent), 1.0);
                                } else if hovered {
                                    cv.fill_round_rect(br, 5.0, hover_pill);
                                }

                                let col = if active {
                                    argb(255, fg)
                                } else {
                                    icon_col
                                };
                                match idx {
                                    1 => {
                                        // Crisp underline bar beneath 'U'
                                        let cx = (br.left + br.right) as f32 * 0.5;
                                        let uy = br.bottom as f32 - ui::scale_px(4, d) as f32;
                                        let hw = ui::scale_px(4, d) as f32;
                                        cv.draw_line(cx - hw, uy, cx + hw, uy, col, 1.3);
                                    }
                                    2 => {
                                        // Crisp strikethrough bar across 'S'
                                        let cx = (br.left + br.right) as f32 * 0.5;
                                        let cy = (br.top + br.bottom) as f32 * 0.5;
                                        let hw = ui::scale_px(5, d) as f32;
                                        cv.draw_line(cx - hw, cy, cx + hw, cy, col, 1.3);
                                    }
                                    3 => cv.draw_icon(IconKind::BulletList, br, col, (d as f32 * 0.88) as u32),
                                    4 => cv.draw_icon(IconKind::NumberList, br, col, (d as f32 * 0.88) as u32),
                                    5 => cv.draw_icon(IconKind::IndentInc, br, col, (d as f32 * 0.88) as u32),
                                    6 => cv.draw_icon(IconKind::IndentDec, br, col, (d as f32 * 0.88) as u32),
                                    _ => {}
                                }
                            }

                            // Current list nesting level pill on right side of format bar (e.g. L1 / L2 / L3)
                            if st.fmt_state.list_kind != ListKind::None {
                                let pill_w = ui::scale_px(28, d);
                                let pill_h = ui::scale_px(17, d);
                                let pill_rc = RECT {
                                    left: cw - pill_w - ui::scale_px(10, d),
                                    top: fb.top + (fb.bottom - fb.top - pill_h) / 2,
                                    right: cw - ui::scale_px(10, d),
                                    bottom: fb.top + (fb.bottom - fb.top + pill_h) / 2,
                                };
                                if pill_rc.left > st.format_btn_rect(6).right + 6 {
                                    cv.fill_round_rect(pill_rc, 8.0, active_fmt_pill);
                                }
                            }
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
                                if dark {
                                    argb(42, 0xA78BFA)
                                } else {
                                    argb(28, 0x7C3AED)
                                },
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
                                if dark {
                                    argb(255, 0xC4B5FD)
                                } else {
                                    argb(255, 0x7C3AED)
                                },
                                (d as f32 * 1.25) as u32,
                            );

                            let in_rc = st.lock_input_box_rect(cw, ch);
                            let in_bg = if dark {
                                argb(255, 0x1A1E26)
                            } else {
                                argb(255, 0xFFFFFF)
                            };
                            let in_brd = if !st.lock_error.is_empty() {
                                argb(220, 0xEF4444)
                            } else if dark {
                                argb(120, 0x94A3B8)
                            } else {
                                argb(140, 0x94A3B8)
                            };
                            cv.fill_round_rect(in_rc, 8.0, in_bg);
                            cv.stroke_round_rect(in_rc, 8.0, in_brd, 1.3);

                            let btn_rc = st.lock_unlock_btn_rect(cw, ch);
                            let (b1, b2) = if st.hover_unlock_btn {
                                (argb(255, 0x6D28D9), argb(255, 0x5B21B6))
                            } else {
                                (argb(255, 0x8B5CF6), argb(255, 0x7C3AED))
                            };
                            cv.fill_round_rect_gradient_v(btn_rc, 8.0, b1, b2);
                        }

                        // Image Strip
                        if st.is_unlocked && !st.thumbs.is_empty() {
                            let strip = st.thumb_strip_rect(cw, ch);
                            cv.fill_rect(
                                strip.left as f32,
                                strip.top as f32,
                                (strip.right - strip.left) as f32,
                                (strip.bottom - strip.top) as f32,
                                argb(255, hdr_bg),
                            );
                            cv.fill_rect(
                                strip.left as f32,
                                strip.top as f32,
                                (strip.right - strip.left) as f32,
                                1.0,
                                divider_col,
                            );

                            for (idx, thumb) in st.thumbs.iter().enumerate() {
                                let cr = st.thumb_card_rect(cw, ch, idx);
                                if cr.right < strip.left || cr.left > strip.right {
                                    continue;
                                }
                                let is_h = st.hover_thumb == Some(idx);
                                cv.fill_round_rect(
                                    cr,
                                    8.0,
                                    if dark {
                                        argb(255, 0x1A1E26)
                                    } else {
                                        argb(255, 0xFFFFFF)
                                    },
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
                                    if is_h {
                                        argb(255, 0x3B82F6)
                                    } else {
                                        divider_col
                                    },
                                    if is_h { 1.8 } else { 1.0 },
                                );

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
                                        if del_h {
                                            argb(245, 0xEF4444)
                                        } else {
                                            argb(190, 0x0F172A)
                                        },
                                    );
                                    cv.draw_icon(
                                        IconKind::Close,
                                        del_rc,
                                        argb(255, 0xFFFFFF),
                                        (d as f32 * 0.72) as u32,
                                    );
                                }
                            }

                            let add_rc = st.add_thumb_card_rect(cw, ch);
                            if add_rc.left < strip.right {
                                cv.fill_round_rect(
                                    add_rc,
                                    8.0,
                                    if st.hover_add_thumb {
                                        hover_pill
                                    } else {
                                        argb(12, 0x0F172A)
                                    },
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
                            if dark {
                                argb(75, 0xFFFFFF)
                            } else {
                                argb(60, 0x0F172A)
                            },
                            d,
                        );
                    }

                    // Format Bar B / U / S labels + Level Pill text
                    if st.is_unlocked {
                        let b0 = st.format_btn_rect(0);
                        ui::draw_text_styled(
                            mem,
                            "B",
                            b0,
                            if st.fmt_state.bold { fg } else { muted_fg },
                            font_fmt_b,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                        let b1 = st.format_btn_rect(1);
                        ui::draw_text_styled(
                            mem,
                            "U",
                            RECT {
                                left: b1.left,
                                top: b1.top - 1,
                                right: b1.right,
                                bottom: b1.bottom - 1,
                            },
                            if st.fmt_state.underline { fg } else { muted_fg },
                            font_fmt_reg,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                        let b2 = st.format_btn_rect(2);
                        ui::draw_text_styled(
                            mem,
                            "S",
                            b2,
                            if st.fmt_state.strikeout { fg } else { muted_fg },
                            font_fmt_reg,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );

                        if st.fmt_state.list_kind != ListKind::None {
                            let fb = st.format_bar_rect(cw);
                            let pill_w = ui::scale_px(28, d);
                            let pill_h = ui::scale_px(17, d);
                            let pill_rc = RECT {
                                left: cw - pill_w - ui::scale_px(10, d),
                                top: fb.top + (fb.bottom - fb.top - pill_h) / 2,
                                right: cw - ui::scale_px(10, d),
                                bottom: fb.top + (fb.bottom - fb.top + pill_h) / 2,
                            };
                            if pill_rc.left > st.format_btn_rect(6).right + 6 {
                                ui::draw_text_styled(
                                    mem,
                                    &format!("L{}", st.fmt_state.list_level + 1),
                                    pill_rc,
                                    fg,
                                    font_small,
                                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                                );
                            }
                        }
                    }

                    // Header title / hover tooltip text
                    let mut title_rc = st.title_rect(cw);
                    let show_cat_dot = st.hover_btn.is_none()
                        && st.hover_fmt_btn.is_none()
                        && st.zoom_hint.is_none()
                        && st.category_color.is_some();
                    if show_cat_dot {
                        title_rc.left += ui::scale_px(13, d);
                    }
                    if title_rc.right > title_rc.left + 8 {
                        let hover_hint = match st.hover_btn {
                            Some(100) => Some("新建便签"),
                            Some(0) => Some(if st.pinned { "取消置顶" } else { "置顶显示" }),
                            Some(1) => Some("插入图片"),
                            Some(2) => Some("配色与字体"),
                            Some(3) => Some("闹钟提醒"),
                            Some(4) => Some(if st.is_protected { "密码管理" } else { "密码锁定" }),
                            Some(5) => Some("便签管理"),
                            Some(6) => Some("隐藏便签"),
                            _ => match st.hover_fmt_btn {
                                Some(0) => Some("加粗 Ctrl+B"),
                                Some(1) => Some("下划线 Ctrl+U"),
                                Some(2) => Some("删除线 Ctrl+Shift+X"),
                                Some(3) => Some("多级无序列表"),
                                Some(4) => Some("多级有序列表"),
                                Some(5) => Some("增加层级 Tab"),
                                Some(6) => Some("减少层级 Shift+Tab"),
                                _ => None,
                            },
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

                    // Lock overlay texts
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
                    let _ = DeleteObject(font_fmt_b);
                    let _ = DeleteObject(font_fmt_reg);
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
            if let Some(st) = get_st(hwnd) {
                if st.is_compact_icon() {
                    expand_docked_sticky(hwnd);
                    return LRESULT(0);
                }
            }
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
                let nfb = st.hit_format_button(x, y);
                let na = st.alarm_text.is_some() && pt_in(st.alarm_bar_rect(cw), x, y);
                let nu = !st.is_unlocked && pt_in(st.lock_unlock_btn_rect(cw, ch), x, y);
                let mut nt = None;
                let mut ntd = None;
                let mut nadd = false;
                if st.is_unlocked
                    && !st.thumbs.is_empty()
                    && pt_in(st.thumb_strip_rect(cw, ch), x, y)
                {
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
                    || nfb != st.hover_fmt_btn
                    || na != st.hover_alarm_bar
                    || nt != st.hover_thumb
                    || ntd != st.hover_thumb_del
                    || nadd != st.hover_add_thumb
                    || nu != st.hover_unlock_btn
                {
                    st.hover_btn = nb;
                    st.hover_fmt_btn = nfb;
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
                    || st.hover_fmt_btn.is_some()
                    || st.hover_alarm_bar
                    || st.hover_thumb.is_some()
                    || st.hover_thumb_del.is_some()
                    || st.hover_add_thumb
                    || st.hover_unlock_btn
                {
                    st.hover_btn = None;
                    st.hover_fmt_btn = None;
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
                    if st.is_compact_icon()
                        || st.hover_btn.is_some()
                        || st.hover_fmt_btn.is_some()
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
                if st.is_compact_icon() {
                    expand_docked_sticky(hwnd);
                    let _ = SetForegroundWindow(hwnd);
                    return LRESULT(0);
                }
                if let Some(btn) = st.hit_header_button(cw, x, y) {
                    handle_header_button_click(hwnd, btn);
                    return LRESULT(0);
                }
                if let Some(fbtn) = st.hit_format_button(x, y) {
                    handle_format_button_click(hwnd, fbtn);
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
                if st.is_unlocked
                    && !st.thumbs.is_empty()
                    && pt_in(st.thumb_strip_rect(cw, ch), x, y)
                {
                    for (idx, thumb) in st.thumbs.iter().enumerate() {
                        let card = st.thumb_card_rect(cw, ch, idx);
                        if pt_in(card, x, y) {
                            let nid = st.note_id.clone();
                            let bid = thumb.blob_id.clone();
                            if pt_in(st.thumb_del_badge_rect(card), x, y) {
                                if ui::msg_confirm(hwnd, "删除图片", "确定从此便签中删除这张图片吗？")
                                {
                                    let _ = state::with_app_mut(|a| {
                                        a.delete_image_from_note(&nid, &bid)
                                    });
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
                if st.is_unlocked
                    && !st.thumbs.is_empty()
                    && pt_in(st.thumb_strip_rect(cw, ch), x, y)
                {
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
            match wparam.0 {
                TIMER_ZOOM_HINT => {
                    let _ = KillTimer(hwnd, TIMER_ZOOM_HINT);
                    if let Some(st) = get_st(hwnd) {
                        st.zoom_hint = None;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
                TIMER_DOCK_POLL => {
                    poll_dock_hover(hwnd);
                }
                TIMER_DOCK_ANIM => {
                    step_dock_animation(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;

            if id == ID_RICHEDIT && code == EN_CHANGE {
                if let Some(st) = get_st(hwnd) {
                    if !st.suppress_change && st.is_unlocked {
                        st.last_typing_at = Some(Instant::now());
                        persist_sticky_body(hwnd);
                        sync_format_state(hwnd);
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
            let _ = KillTimer(hwnd, TIMER_ZOOM_HINT);
            let _ = KillTimer(hwnd, TIMER_DOCK_POLL);
            let _ = KillTimer(hwnd, TIMER_DOCK_ANIM);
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
