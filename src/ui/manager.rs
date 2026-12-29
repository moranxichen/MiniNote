use std::sync::Once;

use chrono::{Local, TimeZone};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DeleteDC,
    DeleteObject, EndPaint, InvalidateRect, SelectObject, SetBkColor, SetTextColor, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, HBRUSH, HDC,
    HFONT, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsIconic, LoadCursorW,
    MoveWindow, RegisterClassExW, SendMessageW, SetCursor, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowTextW, ShowWindow, TrackPopupMenu, CREATESTRUCTW, CS_DBLCLKS, EN_CHANGE,
    EN_KILLFOCUS, EN_SETFOCUS, ES_AUTOHSCROLL, GWLP_USERDATA, HMENU, IDC_ARROW, IDC_HAND,
    MF_SEPARATOR, MF_STRING, MINMAXINFO, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_LEFTALIGN,
    TPM_RIGHTBUTTON, TPM_TOPALIGN, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CREATE,
    WM_CTLCOLOREDIT, WM_DESTROY, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WM_SIZE, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

use crate::alarm;
use crate::model::accent_for_note;
use crate::state;
use crate::ui::gfx::{argb, Canvas, IconKind};
use crate::ui::{self, dialogs, sticky, WM_APP_REFRESH_MANAGER};

const MANAGER_CLASS: PCWSTR = w!("MiniNoteManagerWindowClass");
static REGISTER: Once = Once::new();

const ID_SEARCH_EDIT: usize = 501;

const CMD_NOTE_TOGGLE_OPEN: usize = 4001;
const CMD_NOTE_RENAME: usize = 4002;
const CMD_NOTE_ALARM: usize = 4003;
const CMD_NOTE_SET_PW: usize = 4004;
const CMD_NOTE_LOCK_NOW: usize = 4005;
const CMD_NOTE_CHANGE_PW: usize = 4006;
const CMD_NOTE_REMOVE_PW: usize = 4007;
const CMD_NOTE_DELETE: usize = 4008;
const CMD_NOTE_MOVE_CAT_BASE: usize = 4100;

const CMD_CAT_RENAME: usize = 4301;
const CMD_CAT_DELETE: usize = 4302;

#[derive(Debug, Clone, PartialEq, Eq)]
enum SidebarFilter {
    All,
    OpenOnDesktop,
    WithAlarm,
    Protected,
    Category(String),
}

struct CardItem {
    id: String,
    title: String,
    preview: String,
    color: u32,
    category_name: Option<String>,
    category_color: Option<u32>,
    is_open: bool,
    pinned: bool,
    is_protected: bool,
    is_unlocked: bool,
    image_count: usize,
    alarm_summary: Option<String>,
    updated_str: String,
}

struct SidebarRow {
    filter: SidebarFilter,
    label: String,
    count: usize,
    dot_color: Option<u32>,
}

struct ManagerState {
    dpi: u32,
    search_hwnd: HWND,
    search_font: HFONT,
    search_brush: HBRUSH,
    search_focused: bool,
    search_query: String,
    filter: SidebarFilter,
    scroll_y: i32,
    sidebar_rows: Vec<SidebarRow>,
    cards: Vec<CardItem>,
    selected_note_id: Option<String>,
    tracking_mouse: bool,
    hover_sidebar: Option<usize>,
    hover_card: Option<usize>,
    hover_card_action: Option<usize>,
    hover_new_note: bool,
    hover_new_cat: bool,
    hover_settings: bool,
    hover_search_clear: bool,
    context_note_id: Option<String>,
    context_cat_id: Option<String>,
}

impl ManagerState {
    fn sidebar_w(&self) -> i32 {
        ui::scale_px(228, self.dpi)
    }

    fn topbar_h(&self) -> i32 {
        ui::scale_px(62, self.dpi)
    }

    fn new_note_btn_rect(&self, cw: i32) -> RECT {
        let d = self.dpi;
        let bw = ui::scale_px(114, d);
        let bh = ui::scale_px(36, d);
        let right = cw - ui::scale_px(20, d);
        let top = (self.topbar_h() - bh) / 2;
        RECT {
            left: right - bw,
            top,
            right,
            bottom: top + bh,
        }
    }

    fn search_pill_rect(&self, cw: i32) -> RECT {
        let d = self.dpi;
        let left = self.sidebar_w() + ui::scale_px(20, d);
        let btn = self.new_note_btn_rect(cw);
        let right = (btn.left - ui::scale_px(14, d)).max(left + ui::scale_px(140, d));
        let bh = ui::scale_px(36, d);
        let top = (self.topbar_h() - bh) / 2;
        RECT {
            left,
            top,
            right,
            bottom: top + bh,
        }
    }

    fn search_clear_rect(&self, cw: i32) -> RECT {
        let pill = self.search_pill_rect(cw);
        let sz = ui::scale_px(22, self.dpi);
        let top = pill.top + (pill.bottom - pill.top - sz) / 2;
        RECT {
            left: pill.right - sz - ui::scale_px(8, self.dpi),
            top,
            right: pill.right - ui::scale_px(8, self.dpi),
            bottom: top + sz,
        }
    }

    fn new_cat_btn_rect(&self) -> RECT {
        let d = self.dpi;
        let sw = self.sidebar_w();
        let top = ui::scale_px(226, d);
        RECT {
            left: sw - ui::scale_px(66, d),
            top,
            right: sw - ui::scale_px(14, d),
            bottom: top + ui::scale_px(22, d),
        }
    }

    fn settings_btn_rect(&self, ch: i32) -> RECT {
        let d = self.dpi;
        let sw = self.sidebar_w();
        let pad = ui::scale_px(14, d);
        let bh = ui::scale_px(36, d);
        let bottom = ch - ui::scale_px(32, d);
        RECT {
            left: pad,
            top: bottom - bh,
            right: sw - pad,
            bottom,
        }
    }

    fn sidebar_row_rect(&self, idx: usize) -> RECT {
        let d = self.dpi;
        let sw = self.sidebar_w();
        let row_h = ui::scale_px(34, d);
        let pad_x = ui::scale_px(12, d);
        let y = if idx < 4 {
            ui::scale_px(66, d) + (idx as i32) * ui::scale_px(37, d)
        } else {
            ui::scale_px(256, d) + ((idx - 4) as i32) * ui::scale_px(35, d)
        };
        RECT {
            left: pad_x,
            top: y,
            right: sw - pad_x,
            bottom: y + row_h,
        }
    }

    fn card_rect(&self, cw: i32, idx: usize) -> RECT {
        let d = self.dpi;
        let left = self.sidebar_w() + ui::scale_px(20, d);
        let right = cw - ui::scale_px(22, d);
        let card_h = ui::scale_px(106, d);
        let gap = ui::scale_px(12, d);
        let top =
            self.topbar_h() + ui::scale_px(16, d) + (idx as i32) * (card_h + gap) - self.scroll_y;
        RECT {
            left,
            top,
            right,
            bottom: top + card_h,
        }
    }

    fn card_action_btn_rect(&self, card: RECT) -> RECT {
        let d = self.dpi;
        let bw = ui::scale_px(66, d);
        let bh = ui::scale_px(24, d);
        RECT {
            left: card.right - bw - ui::scale_px(14, d),
            top: card.bottom - bh - ui::scale_px(10, d),
            right: card.right - ui::scale_px(14, d),
            bottom: card.bottom - ui::scale_px(10, d),
        }
    }

    fn max_scroll(&self, ch: i32) -> i32 {
        let d = self.dpi;
        let step = ui::scale_px(118, d);
        let total = (self.cards.len() as i32) * step + ui::scale_px(28, d);
        let visible = (ch - self.topbar_h()).max(1);
        (total - visible).max(0)
    }

    fn rebuild_data(&mut self) {
        let query = self.search_query.trim().to_lowercase();
        let filter = self.filter.clone();

        let (rows, cards) = state::with_app(|app| {
            let total = app.vault.notes.len();
            let open_cnt = app.vault.notes.iter().filter(|n| n.is_open).count();
            let alarm_cnt = app
                .vault
                .notes
                .iter()
                .filter(|n| n.alarm.as_ref().map(|a| a.enabled).unwrap_or(false))
                .count();
            let prot_cnt = app
                .vault
                .notes
                .iter()
                .filter(|n| n.is_password_protected())
                .count();

            let mut rows = vec![
                SidebarRow {
                    filter: SidebarFilter::All,
                    label: "全部便签".to_string(),
                    count: total,
                    dot_color: Some(0x2563EB),
                },
                SidebarRow {
                    filter: SidebarFilter::OpenOnDesktop,
                    label: "桌面显示中".to_string(),
                    count: open_cnt,
                    dot_color: Some(0x10B981),
                },
                SidebarRow {
                    filter: SidebarFilter::WithAlarm,
                    label: "闹钟提醒".to_string(),
                    count: alarm_cnt,
                    dot_color: Some(0xF59E0B),
                },
                SidebarRow {
                    filter: SidebarFilter::Protected,
                    label: "密码保护".to_string(),
                    count: prot_cnt,
                    dot_color: Some(0x7C3AED),
                },
            ];

            for cat in &app.vault.categories {
                let c = app
                    .vault
                    .notes
                    .iter()
                    .filter(|n| n.category_id.as_deref() == Some(cat.id.as_str()))
                    .count();
                rows.push(SidebarRow {
                    filter: SidebarFilter::Category(cat.id.clone()),
                    label: cat.name.clone(),
                    count: c,
                    dot_color: Some(cat.color),
                });
            }

            let mut filtered: Vec<&crate::model::Note> = app
                .vault
                .notes
                .iter()
                .filter(|n| match &filter {
                    SidebarFilter::All => true,
                    SidebarFilter::OpenOnDesktop => n.is_open,
                    SidebarFilter::WithAlarm => {
                        n.alarm.as_ref().map(|a| a.enabled).unwrap_or(false)
                    }
                    SidebarFilter::Protected => n.is_password_protected(),
                    SidebarFilter::Category(cid) => {
                        n.category_id.as_deref() == Some(cid.as_str())
                    }
                })
                .filter(|n| {
                    if query.is_empty() {
                        return true;
                    }
                    if n.display_title().to_lowercase().contains(&query) {
                        return true;
                    }
                    if let Some((body, _, _)) = app.get_note_visible_body(&n.id) {
                        if body.to_lowercase().contains(&query) {
                            return true;
                        }
                    }
                    false
                })
                .collect();

            filtered.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.updated_at.cmp(&a.updated_at)));

            let cards = filtered
                .into_iter()
                .map(|n| {
                    let is_unlocked = app.is_note_unlocked(&n.id);
                    let cat = n.category_id.as_deref().and_then(|cid| {
                        app.vault.categories.iter().find(|c| c.id == cid)
                    });
                    let alarm_summary = n.alarm.as_ref().and_then(|al| {
                        if al.enabled {
                            Some(alarm::format_alarm_summary(al))
                        } else {
                            None
                        }
                    });
                    let updated_str = Local
                        .timestamp_opt(n.updated_at, 0)
                        .single()
                        .map(|dt| dt.format("%m-%d %H:%M").to_string())
                        .unwrap_or_default();
                    let preview = if n.is_password_protected() && is_unlocked {
                        if let Some((content, _, imgs)) = app.get_note_visible_body(&n.id) {
                            let compact: String = content
                                .replace('\r', " ")
                                .replace('\n', "  ")
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ");
                            if compact.is_empty() {
                                if imgs.is_empty() {
                                    "(空白便签)".to_string()
                                } else {
                                    format!("包含 {} 张加密图片", imgs.len())
                                }
                            } else {
                                let mut s: String = compact.chars().take(120).collect();
                                if compact.chars().count() > 120 {
                                    s.push('…');
                                }
                                s
                            }
                        } else {
                            n.preview_text()
                        }
                    } else {
                        n.preview_text()
                    };

                    CardItem {
                        id: n.id.clone(),
                        title: n.display_title(),
                        preview,
                        color: n.color,
                        category_name: cat.map(|c| c.name.clone()),
                        category_color: cat.map(|c| c.color),
                        is_open: n.is_open,
                        pinned: n.pinned,
                        is_protected: n.is_password_protected(),
                        is_unlocked,
                        image_count: n.image_count(),
                        alarm_summary,
                        updated_str,
                    }
                })
                .collect();

            (rows, cards)
        });

        self.sidebar_rows = rows;
        self.cards = cards;
    }
}

fn pt_in(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn draw_badge_pill(
    cv: &Canvas,
    hdc: HDC,
    text: &str,
    right_x: i32,
    y: i32,
    h: i32,
    bg_argb: u32,
    fg_rgb: u32,
    font: HFONT,
    dpi: u32,
) -> i32 {
    let char_w = ui::scale_px(10, dpi);
    let est_w = (text.chars().map(|c| if c.is_ascii() { char_w * 6 / 10 } else { char_w }).sum::<i32>()
        + ui::scale_px(14, dpi))
        .clamp(ui::scale_px(36, dpi), ui::scale_px(160, dpi));
    let rc = RECT {
        left: right_x - est_w,
        top: y,
        right: right_x,
        bottom: y + h,
    };
    cv.fill_round_rect(rc, (h as f32) * 0.5, bg_argb);
    ui::draw_text_styled(
        hdc,
        text,
        rc,
        fg_rgb,
        font,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    rc.left - ui::scale_px(6, dpi)
}

pub fn create_manager_window(show_immediately: bool) -> Result<HWND, String> {
    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        REGISTER.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(manager_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: MANAGER_CLASS,
                hIcon: ui::create_app_hicon(32),
                hIconSm: ui::create_app_hicon(16),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        });

        let (mx, my, mw, mh) = state::with_app(|a| {
            let s = &a.vault.settings;
            let w = s.manager_w.unwrap_or(860);
            let h = s.manager_h.unwrap_or(600);
            let x = s.manager_x.unwrap_or(200);
            let y = s.manager_y.unwrap_or(110);
            ui::clamp_window_to_workarea(x, y, w, h)
        });

        let st = Box::new(ManagerState {
            dpi: 96,
            search_hwnd: HWND::default(),
            search_font: HFONT::default(),
            search_brush: CreateSolidBrush(ui::rgb_to_colorref(0xF1F5F9)),
            search_focused: false,
            search_query: String::new(),
            filter: SidebarFilter::All,
            scroll_y: 0,
            sidebar_rows: Vec::new(),
            cards: Vec::new(),
            selected_note_id: None,
            tracking_mouse: false,
            hover_sidebar: None,
            hover_card: None,
            hover_card_action: None,
            hover_new_note: false,
            hover_new_cat: false,
            hover_settings: false,
            hover_search_clear: false,
            context_note_id: None,
            context_cat_id: None,
        });
        let raw = Box::into_raw(st);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            MANAGER_CLASS,
            w!("MiniNote"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            mx,
            my,
            mw,
            mh,
            None,
            None,
            hinst,
            Some(raw as *const _),
        )
        .map_err(|e| {
            let b = Box::from_raw(raw);
            let _ = DeleteObject(b.search_brush);
            format!("创建主管理窗口失败: {e}")
        })?;

        let th = ui::theme_colors(ui::is_dark_mode());
        ui::set_immersive_dark_titlebar(hwnd, th.dark);
        ui::set_dwm_caption_colors(hwnd, th.titlebar, th.titlebar_text);

        state::with_app_mut(|a| {
            a.manager_hwnd = hwnd;
        });

        refresh_manager();
        if show_immediately {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(hwnd)
    }
}

pub fn show_or_focus_manager() {
    let hwnd = state::with_app(|a| a.manager_hwnd);
    if hwnd.0.is_null() {
        let _ = create_manager_window(true);
        return;
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    refresh_manager();
}

pub fn refresh_manager() {
    let hwnd = state::with_app(|a| a.manager_hwnd);
    if !hwnd.0.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_APP_REFRESH_MANAGER, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn get_st(hwnd: HWND) -> Option<&'static mut ManagerState> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ManagerState;
    if ptr.is_null() {
        None
    } else {
        Some(&mut *ptr)
    }
}

unsafe fn layout_manager(hwnd: HWND) {
    let Some(st) = get_st(hwnd) else {
        return;
    };
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    let d = st.dpi;
    let pill = st.search_pill_rect(cw);
    let ed_h = ui::scale_px(20, d);
    let left_pad = ui::scale_px(36, d);
    let right_pad = ui::scale_px(32, d);
    let _ = MoveWindow(
        st.search_hwnd,
        pill.left + left_pad,
        pill.top + (pill.bottom - pill.top - ed_h) / 2 + ui::scale_px(1, d),
        (pill.right - pill.left - left_pad - right_pad).max(60),
        ed_h,
        true,
    );
    st.scroll_y = st.scroll_y.clamp(0, st.max_scroll(ch));
}

unsafe fn show_note_context_menu(hwnd: HWND, note_id: String) {
    if let Some(st) = get_st(hwnd) {
        st.context_note_id = Some(note_id.clone());
    }
    let info = state::with_app(|a| {
        let n = a.find_note(&note_id)?;
        let cats: Vec<(String, String, bool)> = a
            .vault
            .categories
            .iter()
            .map(|c| {
                (
                    c.id.clone(),
                    c.name.clone(),
                    n.category_id.as_deref() == Some(c.id.as_str()),
                )
            })
            .collect();
        Some((
            n.is_open,
            n.is_password_protected(),
            a.is_note_unlocked(&note_id),
            cats,
        ))
    });
    let Some((is_open, is_prot, is_unlocked, cats)) = info else {
        return;
    };

    let menu = match CreatePopupMenu() {
        Ok(m) => m,
        Err(_) => return,
    };
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        CMD_NOTE_TOGGLE_OPEN,
        if is_open {
            w!("从桌面隐藏")
        } else {
            w!("打开到桌面")
        },
    );
    let _ = AppendMenuW(menu, MF_STRING, CMD_NOTE_RENAME, w!("修改标题..."));
    let _ = AppendMenuW(menu, MF_STRING, CMD_NOTE_ALARM, w!("设置闹钟提醒..."));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

    if !is_prot {
        let _ = AppendMenuW(menu, MF_STRING, CMD_NOTE_SET_PW, w!("设置访问密码..."));
    } else {
        if is_unlocked {
            let _ = AppendMenuW(menu, MF_STRING, CMD_NOTE_LOCK_NOW, w!("立即锁定此便签"));
        }
        let _ = AppendMenuW(menu, MF_STRING, CMD_NOTE_CHANGE_PW, w!("修改访问密码..."));
        let _ = AppendMenuW(menu, MF_STRING, CMD_NOTE_REMOVE_PW, w!("解除密码保护..."));
    }

    if !cats.is_empty() {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        for (idx, (_cid, cname, active)) in cats.iter().enumerate() {
            let txt = if *active {
                format!("分类：✓ {cname}")
            } else {
                format!("移动到分类：{cname}")
            };
            let wtxt = ui::to_wide(&txt);
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_NOTE_MOVE_CAT_BASE + idx,
                PCWSTR(wtxt.as_ptr()),
            );
        }
    }

    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, CMD_NOTE_DELETE, w!("删除便签"));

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

unsafe fn show_category_context_menu(hwnd: HWND, cat_id: String) {
    if let Some(st) = get_st(hwnd) {
        st.context_cat_id = Some(cat_id);
    }
    let menu = match CreatePopupMenu() {
        Ok(m) => m,
        Err(_) => return,
    };
    let _ = AppendMenuW(menu, MF_STRING, CMD_CAT_RENAME, w!("重命名分类..."));
    let _ = AppendMenuW(menu, MF_STRING, CMD_CAT_DELETE, w!("删除分类"));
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

unsafe extern "system" fn manager_wnd_proc(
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
                let font = ui::create_ui_font(10, st.dpi, false);
                st.search_font = font;

                // Borderless EDIT embedded seamlessly inside our GDI+ rounded search pill
                let edit = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    PCWSTR::null(),
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                    0,
                    0,
                    200,
                    22,
                    hwnd,
                    HMENU(ID_SEARCH_EDIT as *mut _),
                    hinst,
                    None,
                )
                .unwrap_or_default();
                SendMessageW(edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
                let cue = ui::to_wide("搜索便签标题或正文内容...");
                SendMessageW(edit, EM_SETCUEBANNER, WPARAM(1), LPARAM(cue.as_ptr() as isize));
                st.search_hwnd = edit;
                st.rebuild_data();
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            if let Some(st) = get_st(hwnd) {
                if HWND(lparam.0 as *mut _) == st.search_hwnd {
                    let hdc = HDC(wparam.0 as *mut _);
                    let th = ui::theme_colors(ui::is_dark_mode());
                    let bg = if st.search_focused { th.input_focus_bg } else { th.input_bg };
                    let old = st.search_brush;
                    st.search_brush = CreateSolidBrush(ui::rgb_to_colorref(bg));
                    if !old.0.is_null() {
                        let _ = DeleteObject(old);
                    }
                    SetBkColor(hdc, ui::rgb_to_colorref(bg));
                    SetTextColor(hdc, ui::rgb_to_colorref(th.text));
                    return LRESULT(st.search_brush.0 as isize);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_APP_REFRESH_MANAGER => {
            let th = ui::theme_colors(ui::is_dark_mode());
            ui::set_immersive_dark_titlebar(hwnd, th.dark);
            ui::set_dwm_caption_colors(hwnd, th.titlebar, th.titlebar_text);
            if let Some(st) = get_st(hwnd) {
                st.rebuild_data();
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                st.scroll_y = st.scroll_y.clamp(0, st.max_scroll(rc.bottom - rc.top));
                let _ = InvalidateRect(hwnd, None, false);
                let _ = InvalidateRect(st.search_hwnd, None, true);
            }
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let d = ui::window_dpi(hwnd);
            mmi.ptMinTrackSize.x = ui::scale_px(660, d);
            mmi.ptMinTrackSize.y = ui::scale_px(460, d);
            LRESULT(0)
        }
        WM_SIZE => {
            layout_manager(hwnd);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            let mut wr = RECT::default();
            if GetWindowRect(hwnd, &mut wr).is_ok() {
                state::with_app_mut(|a| {
                    a.vault.settings.manager_x = Some(wr.left);
                    a.vault.settings.manager_y = Some(wr.top);
                    a.vault.settings.manager_w = Some(wr.right - wr.left);
                    a.vault.settings.manager_h = Some(wr.bottom - wr.top);
                    a.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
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
                    let sw = st.sidebar_w();
                    let tbh = st.topbar_h();
                    let th = ui::theme_colors(ui::is_dark_mode());

                    let font_brand = ui::create_ui_font(12, d, true);
                    let font_bold = ui::create_ui_font_semibold(10, d);
                    let font_reg = ui::create_ui_font(9, d, false);
                    let font_small = ui::create_ui_font(8, d, false);
                    let font_card_title = ui::create_ui_font(10, d, true);

                    // Base canvas
                    ui::fill_solid_rect(mem, rc, th.canvas);

                    if let Some(cv) = Canvas::from_hdc(mem) {
                        // Left Sidebar surface
                        cv.fill_rect(0.0, 0.0, sw as f32, ch as f32, argb(255, th.sidebar));
                        cv.fill_rect((sw - 1) as f32, 0.0, 1.0, ch as f32, argb(255, th.border));

                        // Sidebar Brand Logo
                        let logo_rc = RECT {
                            left: ui::scale_px(16, d),
                            top: ui::scale_px(16, d),
                            right: ui::scale_px(44, d),
                            bottom: ui::scale_px(44, d),
                        };
                        cv.draw_icon(IconKind::Logo, logo_rc, 0, d);

                        // Sidebar Navigation Rows
                        for (idx, row) in st.sidebar_rows.iter().enumerate() {
                            let rr = st.sidebar_row_rect(idx);
                            if rr.bottom > st.settings_btn_rect(ch).top - ui::scale_px(10, d) {
                                break;
                            }
                            let selected = st.filter == row.filter;
                            let hovered = st.hover_sidebar == Some(idx);

                            if selected {
                                cv.fill_round_rect(rr, 8.0, argb(255, th.nav_active_bg));
                                let ind = RECT {
                                    left: rr.left + 2,
                                    top: rr.top + ui::scale_px(7, d),
                                    right: rr.left + ui::scale_px(5, d),
                                    bottom: rr.bottom - ui::scale_px(7, d),
                                };
                                cv.fill_round_rect(ind, 2.0, argb(255, if th.dark { 0x60A5FA } else { 0x2563EB }));
                            } else if hovered {
                                cv.fill_round_rect(rr, 8.0, argb(210, th.nav_hover_bg));
                            }

                            let ic_rc = RECT {
                                left: rr.left + ui::scale_px(10, d),
                                top: rr.top,
                                right: rr.left + ui::scale_px(30, d),
                                bottom: rr.bottom,
                            };
                            let accent_rgb = row.dot_color.unwrap_or(0x64748B);
                            let ic_argb = if selected {
                                argb(255, th.nav_active_fg)
                            } else {
                                argb(220, accent_rgb)
                            };
                            match idx {
                                0 => cv.draw_icon(IconKind::AllNotes, ic_rc, ic_argb, (d as f32 * 0.9) as u32),
                                1 => cv.draw_icon(IconKind::Desktop, ic_rc, ic_argb, (d as f32 * 0.9) as u32),
                                2 => cv.draw_icon(IconKind::Bell { active: false }, ic_rc, ic_argb, (d as f32 * 0.9) as u32),
                                3 => cv.draw_icon(IconKind::Lock { unlocked: false }, ic_rc, ic_argb, (d as f32 * 0.9) as u32),
                                _ => {
                                    let cx = (ic_rc.left + ic_rc.right) as f32 * 0.5;
                                    let cy = (ic_rc.top + ic_rc.bottom) as f32 * 0.5;
                                    cv.fill_circle(cx, cy, ui::scale_px(4, d) as f32, argb(255, accent_rgb));
                                }
                            }

                            // Count badge pill
                            let cnt_rc = RECT {
                                left: rr.right - ui::scale_px(34, d),
                                top: rr.top + ui::scale_px(7, d),
                                right: rr.right - ui::scale_px(8, d),
                                bottom: rr.bottom - ui::scale_px(7, d),
                            };
                            cv.fill_round_rect(
                                cnt_rc,
                                9.0,
                                argb(255, if selected { th.count_pill_active_bg } else { th.count_pill_bg }),
                            );
                        }

                        // Divider above categories
                        cv.fill_rect(
                            ui::scale_px(16, d) as f32,
                            ui::scale_px(216, d) as f32,
                            (sw - ui::scale_px(32, d)) as f32,
                            1.0,
                            argb(255, th.divider),
                        );

                        // "+ 新建" category button
                        let ncb = st.new_cat_btn_rect();
                        cv.fill_round_rect(
                            ncb,
                            6.0,
                            argb(255, if st.hover_new_cat { th.nav_active_bg } else { th.count_pill_bg }),
                        );

                        // Bottom Settings button card
                        let sbr = st.settings_btn_rect(ch);
                        cv.fill_round_rect(
                            sbr,
                            9.0,
                            argb(255, if st.hover_settings { th.btn_sec_hover } else { th.btn_sec_bg }),
                        );
                        cv.stroke_round_rect(
                            sbr,
                            9.0,
                            argb(255, if st.hover_settings { 0x3B82F6 } else { th.btn_sec_border }),
                            1.1,
                        );
                        let gear_rc = RECT {
                            left: sbr.left + ui::scale_px(12, d),
                            top: sbr.top,
                            right: sbr.left + ui::scale_px(32, d),
                            bottom: sbr.bottom,
                        };
                        cv.draw_icon(IconKind::Settings, gear_rc, argb(220, th.text_muted), (d as f32 * 0.88) as u32);

                        // Cards List
                        if st.cards.is_empty() {
                            let cx = sw + (cw - sw) / 2;
                            let cy = tbh + (ch - tbh) / 2 - ui::scale_px(36, d);
                            let sz = ui::scale_px(56, d);
                            let emblem = RECT {
                                left: cx - sz / 2,
                                top: cy - sz / 2,
                                right: cx + sz / 2,
                                bottom: cy + sz / 2,
                            };
                            cv.fill_circle(cx as f32, cy as f32, sz as f32 * 0.68, argb(28, 0xF59E0B));
                            cv.draw_icon(IconKind::Logo, emblem, 0, d);
                        } else {
                            for (idx, card) in st.cards.iter().enumerate() {
                                let cr = st.card_rect(cw, idx);
                                if cr.bottom <= tbh || cr.top >= ch {
                                    continue;
                                }
                                let selected = st.selected_note_id.as_deref() == Some(card.id.as_str());
                                let hovered = st.hover_card == Some(idx);

                                if !th.dark {
                                    cv.draw_card_shadow(cr, 12.0);
                                }
                                cv.fill_round_rect(
                                    cr,
                                    12.0,
                                    argb(255, if hovered { th.card_hover } else { th.card }),
                                );
                                let border = if selected {
                                    argb(255, 0x3B82F6)
                                } else if hovered {
                                    argb(255, th.card_border_hover)
                                } else {
                                    argb(255, th.card_border)
                                };
                                cv.stroke_round_rect(cr, 12.0, border, if selected { 1.6 } else { 1.0 });

                                // Left colored vertical accent bar
                                let stripe = RECT {
                                    left: cr.left + ui::scale_px(4, d),
                                    top: cr.top + ui::scale_px(10, d),
                                    right: cr.left + ui::scale_px(9, d),
                                    bottom: cr.bottom - ui::scale_px(10, d),
                                };
                                cv.fill_round_rect(stripe, 3.0, argb(255, accent_for_note(card.color)));

                                // Color swatch chip next to title
                                let chip_x = cr.left + ui::scale_px(22, d);
                                let chip_y = cr.top + ui::scale_px(21, d);
                                cv.fill_circle(chip_x as f32, chip_y as f32, ui::scale_px(5, d) as f32, argb(255, card.color));
                                cv.stroke_circle(
                                    chip_x as f32,
                                    chip_y as f32,
                                    ui::scale_px(5, d) as f32,
                                    if th.dark { argb(90, 0xFFFFFF) } else { argb(65, 0x0F172A) },
                                    1.0,
                                );

                                // Hover quick Open/Hide pill button
                                if hovered || selected {
                                    let ab = st.card_action_btn_rect(cr);
                                    let ah = st.hover_card_action == Some(idx);
                                    let (ab_bg, ab_brd) = if card.is_open {
                                        if ah {
                                            (argb(255, th.seg_hover), argb(255, th.btn_sec_border))
                                        } else {
                                            (argb(255, th.seg_bg), argb(255, th.border))
                                        }
                                    } else if ah {
                                        (argb(255, 0x1D4ED8), argb(255, 0x1D4ED8))
                                    } else {
                                        (argb(255, 0x2563EB), argb(255, 0x2563EB))
                                    };
                                    cv.fill_round_rect(ab, 6.0, ab_bg);
                                    cv.stroke_round_rect(ab, 6.0, ab_brd, 1.0);
                                }
                            }

                            // Slim scrollbar thumb
                            let max_sc = st.max_scroll(ch);
                            if max_sc > 0 {
                                let track_top = tbh + ui::scale_px(10, d);
                                let track_h = (ch - track_top - ui::scale_px(10, d)).max(40);
                                let visible = (ch - tbh).max(1) as f32;
                                let total = visible + max_sc as f32;
                                let thumb_h = ((visible / total) * track_h as f32)
                                    .clamp(ui::scale_px(32, d) as f32, track_h as f32)
                                    as i32;
                                let ratio = st.scroll_y as f32 / max_sc as f32;
                                let thumb_y = track_top + ((track_h - thumb_h) as f32 * ratio).round() as i32;
                                let sb_rc = RECT {
                                    left: cw - ui::scale_px(9, d),
                                    top: thumb_y,
                                    right: cw - ui::scale_px(4, d),
                                    bottom: thumb_y + thumb_h,
                                };
                                cv.fill_round_rect(sb_rc, 3.0, argb(120, 0x64748B));
                            }
                        }

                        // Text pass on cards
                        for (idx, card) in st.cards.iter().enumerate() {
                            let cr = st.card_rect(cw, idx);
                            if cr.bottom <= tbh || cr.top >= ch {
                                continue;
                            }
                            let selected = st.selected_note_id.as_deref() == Some(card.id.as_str());
                            let hovered = st.hover_card == Some(idx);

                            let content_left = cr.left + ui::scale_px(34, d);
                            let content_right = cr.right - ui::scale_px(14, d);

                            let badge_y = cr.top + ui::scale_px(11, d);
                            let badge_h = ui::scale_px(20, d);
                            let mut bx = content_right;

                            if let Some(al) = &card.alarm_summary {
                                bx = draw_badge_pill(
                                    &cv,
                                    mem,
                                    &format!("⏰ {al}"),
                                    bx,
                                    badge_y,
                                    badge_h,
                                    if th.dark { argb(52, 0xF59E0B) } else { argb(38, 0xF59E0B) },
                                    if th.dark { 0xFCD34D } else { 0xB45309 },
                                    font_small,
                                    d,
                                );
                            }
                            if card.is_protected {
                                let (lbl, bg, fg) = if card.is_unlocked {
                                    (
                                        "已解锁",
                                        if th.dark { argb(48, 0x10B981) } else { argb(34, 0x10B981) },
                                        if th.dark { 0x34D399 } else { 0x047857 },
                                    )
                                } else {
                                    (
                                        "🔒加密",
                                        if th.dark { argb(56, 0x8B5CF6) } else { argb(36, 0x7C3AED) },
                                        if th.dark { 0xC4B5FD } else { 0x6D28D9 },
                                    )
                                };
                                bx = draw_badge_pill(&cv, mem, lbl, bx, badge_y, badge_h, bg, fg, font_small, d);
                            }
                            if card.image_count > 0 {
                                bx = draw_badge_pill(
                                    &cv,
                                    mem,
                                    &format!("图×{}", card.image_count),
                                    bx,
                                    badge_y,
                                    badge_h,
                                    if th.dark { argb(55, 0x94A3B8) } else { argb(26, 0x475569) },
                                    if th.dark { 0xCBD5E1 } else { 0x334155 },
                                    font_small,
                                    d,
                                );
                            }
                            if card.is_open {
                                bx = draw_badge_pill(
                                    &cv,
                                    mem,
                                    "桌面中",
                                    bx,
                                    badge_y,
                                    badge_h,
                                    if th.dark { argb(46, 0x10B981) } else { argb(32, 0x10B981) },
                                    if th.dark { 0x34D399 } else { 0x047857 },
                                    font_small,
                                    d,
                                );
                            }
                            if card.pinned {
                                bx = draw_badge_pill(
                                    &cv,
                                    mem,
                                    "置顶",
                                    bx,
                                    badge_y,
                                    badge_h,
                                    if th.dark { argb(50, 0x3B82F6) } else { argb(32, 0x2563EB) },
                                    if th.dark { 0x60A5FA } else { 0x1D4ED8 },
                                    font_small,
                                    d,
                                );
                            }

                            // Card Title
                            ui::draw_text_styled(
                                mem,
                                &card.title,
                                RECT {
                                    left: content_left,
                                    top: cr.top + ui::scale_px(10, d),
                                    right: (bx - ui::scale_px(4, d)).max(content_left + 40),
                                    bottom: cr.top + ui::scale_px(32, d),
                                },
                                th.text,
                                font_card_title,
                                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                            );

                            // 2-line Preview text
                            ui::draw_text_styled(
                                mem,
                                &card.preview,
                                RECT {
                                    left: cr.left + ui::scale_px(20, d),
                                    top: cr.top + ui::scale_px(36, d),
                                    right: content_right,
                                    bottom: cr.bottom - ui::scale_px(34, d),
                                },
                                if card.is_protected && !card.is_unlocked {
                                    if th.dark { 0xC4B5FD } else { 0x7C3AED }
                                } else {
                                    th.text_sec
                                },
                                font_reg,
                                DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS,
                            );

                            // Bottom metadata row
                            let cat_name = card.category_name.as_deref().unwrap_or("未分类");
                            let cat_col = card.category_color.unwrap_or(0x64748B);
                            let cat_pill = RECT {
                                left: cr.left + ui::scale_px(20, d),
                                top: cr.bottom - ui::scale_px(30, d),
                                right: cr.left + ui::scale_px(96, d),
                                bottom: cr.bottom - ui::scale_px(11, d),
                            };
                            cv.fill_round_rect(
                                cat_pill,
                                9.0,
                                if th.dark { argb(46, cat_col) } else { argb(26, cat_col) },
                            );
                            ui::draw_text_styled(
                                mem,
                                cat_name,
                                cat_pill,
                                cat_col,
                                font_small,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                            );

                            let time_right = if hovered || selected {
                                st.card_action_btn_rect(cr).left - ui::scale_px(10, d)
                            } else {
                                content_right
                            };
                            ui::draw_text_styled(
                                mem,
                                &format!("更新于 {}", card.updated_str),
                                RECT {
                                    left: cat_pill.right + ui::scale_px(10, d),
                                    top: cr.bottom - ui::scale_px(30, d),
                                    right: time_right,
                                    bottom: cr.bottom - ui::scale_px(10, d),
                                },
                                th.text_subtle,
                                font_small,
                                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                            );

                            if hovered || selected {
                                let ab = st.card_action_btn_rect(cr);
                                ui::draw_text_styled(
                                    mem,
                                    if card.is_open { "隐藏便签" } else { "打开便签" },
                                    ab,
                                    if card.is_open { th.text_sec } else { 0xFFFFFF },
                                    font_small,
                                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                                );
                            }
                        }

                        // Right Top Bar
                        cv.fill_rect(sw as f32, 0.0, (cw - sw) as f32, tbh as f32, argb(255, th.topbar));
                        cv.fill_rect(sw as f32, (tbh - 1) as f32, (cw - sw) as f32, 1.0, argb(255, th.border));

                        // Search Pill Container
                        let pill = st.search_pill_rect(cw);
                        cv.fill_round_rect(
                            pill,
                            18.0,
                            argb(255, if st.search_focused { th.input_focus_bg } else { th.input_bg }),
                        );
                        cv.stroke_round_rect(
                            pill,
                            18.0,
                            argb(255, if st.search_focused { 0x3B82F6 } else { th.border }),
                            if st.search_focused { 1.5 } else { 1.0 },
                        );
                        let mag_rc = RECT {
                            left: pill.left + ui::scale_px(10, d),
                            top: pill.top,
                            right: pill.left + ui::scale_px(30, d),
                            bottom: pill.bottom,
                        };
                        cv.draw_icon(
                            IconKind::Search,
                            mag_rc,
                            if st.search_focused {
                                argb(255, 0x3B82F6)
                            } else {
                                argb(200, th.text_muted)
                            },
                            (d as f32 * 0.85) as u32,
                        );
                        if !st.search_query.is_empty() {
                            let clr = st.search_clear_rect(cw);
                            if st.hover_search_clear {
                                cv.fill_round_rect(clr, 11.0, argb(255, th.seg_hover));
                            }
                            cv.draw_icon(IconKind::Close, clr, argb(200, th.text_muted), (d as f32 * 0.75) as u32);
                        }

                        // "+ 新建便签" gradient primary CTA
                        let nnb = st.new_note_btn_rect(cw);
                        let (c1, c2) = if st.hover_new_note {
                            (argb(255, 0x2563EB), argb(255, 0x1D4ED8))
                        } else {
                            (argb(255, 0x3B82F6), argb(255, 0x2563EB))
                        };
                        cv.fill_round_rect_gradient_v(nnb, 10.0, c1, c2);
                        let plus_rc = RECT {
                            left: nnb.left + ui::scale_px(12, d),
                            top: nnb.top,
                            right: nnb.left + ui::scale_px(28, d),
                            bottom: nnb.bottom,
                        };
                        cv.draw_icon(IconKind::Plus, plus_rc, argb(255, 0xFFFFFF), (d as f32 * 0.85) as u32);
                    }

                    // Sidebar & Topbar Texts
                    ui::draw_text_styled(
                        mem,
                        "MiniNote",
                        RECT {
                            left: ui::scale_px(52, d),
                            top: ui::scale_px(13, d),
                            right: sw - ui::scale_px(12, d),
                            bottom: ui::scale_px(33, d),
                        },
                        th.text,
                        font_brand,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                    ui::draw_text_styled(
                        mem,
                        "轻量加密桌面便签",
                        RECT {
                            left: ui::scale_px(52, d),
                            top: ui::scale_px(32, d),
                            right: sw - ui::scale_px(12, d),
                            bottom: ui::scale_px(48, d),
                        },
                        th.text_muted,
                        font_small,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );

                    for (idx, row) in st.sidebar_rows.iter().enumerate() {
                        let rr = st.sidebar_row_rect(idx);
                        if rr.bottom > st.settings_btn_rect(ch).top - ui::scale_px(10, d) {
                            break;
                        }
                        let selected = st.filter == row.filter;
                        ui::draw_text_styled(
                            mem,
                            &row.label,
                            RECT {
                                left: rr.left + ui::scale_px(34, d),
                                top: rr.top,
                                right: rr.right - ui::scale_px(38, d),
                                bottom: rr.bottom,
                            },
                            if selected { th.nav_active_fg } else { th.text },
                            if selected { font_bold } else { font_reg },
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                        );
                        ui::draw_text_styled(
                            mem,
                            &row.count.to_string(),
                            RECT {
                                left: rr.right - ui::scale_px(34, d),
                                top: rr.top,
                                right: rr.right - ui::scale_px(8, d),
                                bottom: rr.bottom,
                            },
                            if selected { th.nav_active_fg } else { th.text_muted },
                            font_small,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }

                    ui::draw_text_styled(
                        mem,
                        "分类列表",
                        RECT {
                            left: ui::scale_px(16, d),
                            top: ui::scale_px(226, d),
                            right: sw - ui::scale_px(72, d),
                            bottom: ui::scale_px(248, d),
                        },
                        th.text_muted,
                        font_small,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                    ui::draw_text_styled(
                        mem,
                        "+ 新建",
                        st.new_cat_btn_rect(),
                        th.nav_active_fg,
                        font_small,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );

                    let sbr = st.settings_btn_rect(ch);
                    ui::draw_text_styled(
                        mem,
                        "系统设置 · 外观 / 路径",
                        RECT {
                            left: sbr.left + ui::scale_px(36, d),
                            top: sbr.top,
                            right: sbr.right - ui::scale_px(8, d),
                            bottom: sbr.bottom,
                        },
                        th.text_sec,
                        font_small,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                    ui::draw_text_styled(
                        mem,
                        "XChaCha20 本地加密已保护",
                        RECT {
                            left: ui::scale_px(14, d),
                            top: ch - ui::scale_px(24, d),
                            right: sw - ui::scale_px(14, d),
                            bottom: ch - ui::scale_px(6, d),
                        },
                        th.text_subtle,
                        font_small,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );

                    let nnb = st.new_note_btn_rect(cw);
                    ui::draw_text_styled(
                        mem,
                        "新建便签",
                        RECT {
                            left: nnb.left + ui::scale_px(22, d),
                            top: nnb.top,
                            right: nnb.right - ui::scale_px(8, d),
                            bottom: nnb.bottom,
                        },
                        0xFFFFFF,
                        font_bold,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );

                    if st.cards.is_empty() {
                        let cy = tbh + (ch - tbh) / 2 + ui::scale_px(14, d);
                        ui::draw_text_styled(
                            mem,
                            "当前列表暂无便签",
                            RECT {
                                left: sw + ui::scale_px(24, d),
                                top: cy,
                                right: cw - ui::scale_px(24, d),
                                bottom: cy + ui::scale_px(26, d),
                            },
                            th.text,
                            font_bold,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                        ui::draw_text_styled(
                            mem,
                            "点击右上角「新建便签」创建桌面便签，支持 Ctrl+V 粘贴截图",
                            RECT {
                                left: sw + ui::scale_px(24, d),
                                top: cy + ui::scale_px(28, d),
                                right: cw - ui::scale_px(24, d),
                                bottom: cy + ui::scale_px(54, d),
                            },
                            th.text_subtle,
                            font_small,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }

                    let _ = DeleteObject(font_brand);
                    let _ = DeleteObject(font_bold);
                    let _ = DeleteObject(font_reg);
                    let _ = DeleteObject(font_small);
                    let _ = DeleteObject(font_card_title);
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
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            let ch = rc.bottom - rc.top;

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
                let mut hs = None;
                for idx in 0..st.sidebar_rows.len() {
                    let rr = st.sidebar_row_rect(idx);
                    if rr.bottom <= st.settings_btn_rect(ch).top - ui::scale_px(10, st.dpi)
                        && pt_in(rr, x, y)
                    {
                        hs = Some(idx);
                        break;
                    }
                }
                let mut hc = None;
                let mut hca = None;
                if x > st.sidebar_w() && y > st.topbar_h() {
                    for idx in 0..st.cards.len() {
                        let cr = st.card_rect(cw, idx);
                        if pt_in(cr, x, y) {
                            hc = Some(idx);
                            if pt_in(st.card_action_btn_rect(cr), x, y) {
                                hca = Some(idx);
                            }
                            break;
                        }
                    }
                }
                let hnn = pt_in(st.new_note_btn_rect(cw), x, y);
                let hnc = pt_in(st.new_cat_btn_rect(), x, y);
                let hset = pt_in(st.settings_btn_rect(ch), x, y);
                let hclr = !st.search_query.is_empty() && pt_in(st.search_clear_rect(cw), x, y);

                if hs != st.hover_sidebar
                    || hc != st.hover_card
                    || hca != st.hover_card_action
                    || hnn != st.hover_new_note
                    || hnc != st.hover_new_cat
                    || hset != st.hover_settings
                    || hclr != st.hover_search_clear
                {
                    st.hover_sidebar = hs;
                    st.hover_card = hc;
                    st.hover_card_action = hca;
                    st.hover_new_note = hnn;
                    st.hover_new_cat = hnc;
                    st.hover_settings = hset;
                    st.hover_search_clear = hclr;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(st) = get_st(hwnd) {
                st.tracking_mouse = false;
                if st.hover_sidebar.is_some()
                    || st.hover_card.is_some()
                    || st.hover_card_action.is_some()
                    || st.hover_new_note
                    || st.hover_new_cat
                    || st.hover_settings
                    || st.hover_search_clear
                {
                    st.hover_sidebar = None;
                    st.hover_card = None;
                    st.hover_card_action = None;
                    st.hover_new_note = false;
                    st.hover_new_cat = false;
                    st.hover_settings = false;
                    st.hover_search_clear = false;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if let Some(st) = get_st(hwnd) {
                if st.hover_sidebar.is_some()
                    || st.hover_card.is_some()
                    || st.hover_new_note
                    || st.hover_new_cat
                    || st.hover_settings
                    || st.hover_search_clear
                {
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
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            let ch = rc.bottom - rc.top;

            if let Some(st) = get_st(hwnd) {
                if !st.search_query.is_empty() && pt_in(st.search_clear_rect(cw), x, y) {
                    let _ = SetWindowTextW(st.search_hwnd, w!(""));
                    st.search_query.clear();
                    st.scroll_y = 0;
                    st.rebuild_data();
                    let _ = InvalidateRect(hwnd, None, false);
                    return LRESULT(0);
                }
                if pt_in(st.new_note_btn_rect(cw), x, y) {
                    let cat_opt = match &st.filter {
                        SidebarFilter::Category(cid) => Some(cid.clone()),
                        _ => None,
                    };
                    let new_id = state::with_app_mut(|a| a.create_note(cat_opt));
                    sticky::open_or_focus_sticky(&new_id);
                    st.rebuild_data();
                    let _ = InvalidateRect(hwnd, None, false);
                    return LRESULT(0);
                }
                if pt_in(st.new_cat_btn_rect(), x, y) {
                    if let Some(name) = dialogs::show_text_input_dialog(
                        hwnd,
                        "新建分类",
                        "请输入新分类名称：",
                        "",
                    ) {
                        let trimmed = name.trim();
                        if !trimmed.is_empty() {
                            let cat = state::with_app_mut(|a| {
                                a.create_category(trimmed.to_string(), None)
                            });
                            st.filter = SidebarFilter::Category(cat.id);
                            st.scroll_y = 0;
                            st.rebuild_data();
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                    }
                    return LRESULT(0);
                }
                if pt_in(st.settings_btn_rect(ch), x, y) {
                    dialogs::show_settings_dialog(hwnd);
                    st.rebuild_data();
                    let _ = InvalidateRect(hwnd, None, false);
                    return LRESULT(0);
                }

                for idx in 0..st.sidebar_rows.len() {
                    let rr = st.sidebar_row_rect(idx);
                    if rr.bottom <= st.settings_btn_rect(ch).top - ui::scale_px(10, st.dpi)
                        && pt_in(rr, x, y)
                    {
                        st.filter = st.sidebar_rows[idx].filter.clone();
                        st.scroll_y = 0;
                        st.rebuild_data();
                        let _ = InvalidateRect(hwnd, None, false);
                        return LRESULT(0);
                    }
                }

                if x > st.sidebar_w() && y > st.topbar_h() {
                    for idx in 0..st.cards.len() {
                        let cr = st.card_rect(cw, idx);
                        if pt_in(cr, x, y) {
                            let nid = st.cards[idx].id.clone();
                            let is_open = st.cards[idx].is_open;
                            st.selected_note_id = Some(nid.clone());
                            if pt_in(st.card_action_btn_rect(cr), x, y) {
                                if is_open {
                                    state::with_app_mut(|a| {
                                        if let Some(n) = a.find_note_mut(&nid) {
                                            n.is_open = false;
                                            a.dirty = true;
                                        }
                                    });
                                    sticky::close_sticky_if_open(&nid);
                                } else {
                                    sticky::open_or_focus_sticky(&nid);
                                }
                                st.rebuild_data();
                            }
                            let _ = InvalidateRect(hwnd, None, false);
                            return LRESULT(0);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            if let Some(st) = get_st(hwnd) {
                if x > st.sidebar_w() && y > st.topbar_h() {
                    for idx in 0..st.cards.len() {
                        if pt_in(st.card_rect(cw, idx), x, y) {
                            let nid = st.cards[idx].id.clone();
                            sticky::open_or_focus_sticky(&nid);
                            st.rebuild_data();
                            let _ = InvalidateRect(hwnd, None, false);
                            return LRESULT(0);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            let ch = rc.bottom - rc.top;
            if let Some(st) = get_st(hwnd) {
                if x <= st.sidebar_w() {
                    for idx in 4..st.sidebar_rows.len() {
                        let rr = st.sidebar_row_rect(idx);
                        if rr.bottom <= st.settings_btn_rect(ch).top - ui::scale_px(10, st.dpi)
                            && pt_in(rr, x, y)
                        {
                            if let SidebarFilter::Category(cid) = &st.sidebar_rows[idx].filter {
                                show_category_context_menu(hwnd, cid.clone());
                                return LRESULT(0);
                            }
                        }
                    }
                } else if y > st.topbar_h() {
                    for idx in 0..st.cards.len() {
                        if pt_in(st.card_rect(cw, idx), x, y) {
                            let nid = st.cards[idx].id.clone();
                            st.selected_note_id = Some(nid.clone());
                            show_note_context_menu(hwnd, nid);
                            return LRESULT(0);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let ch = rc.bottom - rc.top;
            if let Some(st) = get_st(hwnd) {
                let max_sc = st.max_scroll(ch);
                st.scroll_y = (st.scroll_y - (delta / 120) * ui::scale_px(72, st.dpi)).clamp(0, max_sc);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;

            if id == ID_SEARCH_EDIT {
                if code == EN_CHANGE {
                    if let Some(st) = get_st(hwnd) {
                        st.search_query = ui::get_window_text(st.search_hwnd);
                        st.scroll_y = 0;
                        st.rebuild_data();
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    return LRESULT(0);
                } else if code == EN_SETFOCUS || code == EN_KILLFOCUS {
                    if let Some(st) = get_st(hwnd) {
                        st.search_focused = code == EN_SETFOCUS;
                        let _ = InvalidateRect(hwnd, None, false);
                        let _ = InvalidateRect(st.search_hwnd, None, true);
                    }
                    return LRESULT(0);
                }
            }

            if let Some(st) = get_st(hwnd) {
                match id {
                    CMD_NOTE_TOGGLE_OPEN => {
                        if let Some(nid) = st.context_note_id.clone() {
                            let is_open = state::with_app(|a| {
                                a.find_note(&nid).map(|n| n.is_open).unwrap_or(false)
                            });
                            if is_open {
                                state::with_app_mut(|a| {
                                    if let Some(n) = a.find_note_mut(&nid) {
                                        n.is_open = false;
                                        a.dirty = true;
                                    }
                                });
                                sticky::close_sticky_if_open(&nid);
                            } else {
                                sticky::open_or_focus_sticky(&nid);
                            }
                            st.rebuild_data();
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                    }
                    CMD_NOTE_RENAME => {
                        if let Some(nid) = st.context_note_id.clone() {
                            let cur = state::with_app(|a| {
                                a.find_note(&nid).map(|n| n.title.clone()).unwrap_or_default()
                            });
                            if let Some(nt) = dialogs::show_text_input_dialog(
                                hwnd,
                                "修改便签标题",
                                "请输入便签标题（留空自动使用正文首行）：",
                                &cur,
                            ) {
                                state::with_app_mut(|a| {
                                    if let Some(n) = a.find_note_mut(&nid) {
                                        n.title = nt.trim().to_string();
                                        n.updated_at = Local::now().timestamp();
                                        a.dirty = true;
                                    }
                                });
                                sticky::refresh_sticky(&nid);
                                st.rebuild_data();
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    CMD_NOTE_ALARM => {
                        if let Some(nid) = st.context_note_id.clone() {
                            dialogs::show_alarm_dialog(hwnd, &nid);
                            sticky::refresh_sticky(&nid);
                            st.rebuild_data();
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                    }
                    CMD_NOTE_SET_PW => {
                        if let Some(nid) = st.context_note_id.clone() {
                            dialogs::show_set_password_dialog(hwnd, &nid);
                            sticky::refresh_sticky(&nid);
                            st.rebuild_data();
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                    }
                    CMD_NOTE_LOCK_NOW => {
                        if let Some(nid) = st.context_note_id.clone() {
                            state::with_app_mut(|a| a.lock_note(&nid));
                            sticky::refresh_sticky(&nid);
                            st.rebuild_data();
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                    }
                    CMD_NOTE_CHANGE_PW => {
                        if let Some(nid) = st.context_note_id.clone() {
                            dialogs::show_change_password_dialog(hwnd, &nid);
                        }
                    }
                    CMD_NOTE_REMOVE_PW => {
                        if let Some(nid) = st.context_note_id.clone() {
                            dialogs::show_remove_password_dialog(hwnd, &nid);
                            sticky::refresh_sticky(&nid);
                            st.rebuild_data();
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                    }
                    CMD_NOTE_DELETE => {
                        if let Some(nid) = st.context_note_id.clone() {
                            if ui::msg_confirm(
                                hwnd,
                                "删除便签",
                                "确定要永久删除这条便签及其附带图片吗？此操作无法撤销。",
                            ) {
                                let open_hw = state::with_app_mut(|a| a.delete_note(&nid));
                                if let Some(hw) = open_hw {
                                    let _ = DestroyWindow(hw);
                                }
                                st.rebuild_data();
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    x if x >= CMD_NOTE_MOVE_CAT_BASE && x < CMD_NOTE_MOVE_CAT_BASE + 100 => {
                        let idx = x - CMD_NOTE_MOVE_CAT_BASE;
                        if let Some(nid) = st.context_note_id.clone() {
                            let target = state::with_app(|a| {
                                a.vault.categories.get(idx).map(|c| c.id.clone())
                            });
                            if let Some(cid) = target {
                                state::with_app_mut(|a| {
                                    if let Some(n) = a.find_note_mut(&nid) {
                                        n.category_id = Some(cid);
                                        n.updated_at = Local::now().timestamp();
                                        a.dirty = true;
                                    }
                                });
                                sticky::refresh_sticky(&nid);
                                st.rebuild_data();
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    CMD_CAT_RENAME => {
                        if let Some(cid) = st.context_cat_id.clone() {
                            let cur_name = state::with_app(|a| {
                                a.vault
                                    .categories
                                    .iter()
                                    .find(|c| c.id == cid)
                                    .map(|c| c.name.clone())
                                    .unwrap_or_default()
                            });
                            if let Some(new_name) = dialogs::show_text_input_dialog(
                                hwnd,
                                "重命名分类",
                                "请输入新的分类名称：",
                                &cur_name,
                            ) {
                                let trimmed = new_name.trim();
                                if !trimmed.is_empty() {
                                    state::with_app_mut(|a| {
                                        a.rename_category(&cid, trimmed.to_string(), None);
                                    });
                                    st.rebuild_data();
                                    let _ = InvalidateRect(hwnd, None, false);
                                }
                            }
                        }
                    }
                    CMD_CAT_DELETE => {
                        if let Some(cid) = st.context_cat_id.clone() {
                            if ui::msg_confirm(
                                hwnd,
                                "删除分类",
                                "确定删除此分类吗？该分类下的便签不会被删除，仅改为「未分类」。",
                            ) {
                                state::with_app_mut(|a| a.delete_category(&cid));
                                if st.filter == SidebarFilter::Category(cid) {
                                    st.filter = SidebarFilter::All;
                                }
                                st.rebuild_data();
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ManagerState;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let boxed = Box::from_raw(ptr);
                if !boxed.search_font.0.is_null() {
                    let _ = DeleteObject(boxed.search_font);
                }
                if !boxed.search_brush.0.is_null() {
                    let _ = DeleteObject(boxed.search_brush);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
