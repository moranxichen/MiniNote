use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Once;

use chrono::{Datelike, Local, Timelike};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, SetBkColor,
    SetBkMode, SetTextColor, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, DT_WORDBREAK, HBRUSH, HDC, HFONT, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    SetWindowTheme, DRAWITEMSTRUCT, EM_SETCUEBANNER, ODS_SELECTED, TBM_SETPOS, TBM_SETRANGE,
    TRACKBAR_CLASSW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, IsDialogMessageW, IsWindow, LoadCursorW,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW,
    ShowWindow, TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON,
    BS_OWNERDRAW, CREATESTRUCTW, CS_DROPSHADOW, EN_CHANGE, ES_AUTOHSCROLL, ES_NUMBER, ES_PASSWORD,
    ES_READONLY, GWLP_USERDATA, HMENU, IDC_ARROW, LBN_DBLCLK, LBN_SELCHANGE, LBS_NOINTEGRALHEIGHT,
    LBS_NOTIFY, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, MSG, SM_CXSCREEN,
    SM_CYSCREEN, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CREATE,
    WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_DRAWITEM, WM_HSCROLL, WM_KEYDOWN, WM_PAINT, WM_SETFONT, WNDCLASSEXW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_CLIPCHILDREN, WS_EX_DLGMODALFRAME, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_GROUP,
    WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::alarm::{self, WEEKDAY_NAMES};
use crate::autostart;
use crate::model::{AlarmConfig, AlarmRepeat, COLOR_PRESETS};
use crate::state::{self, FiredAlarm};
use crate::storage::{MigrationMode, StorageEngine};
use crate::ui::gfx::{argb, Canvas, IconKind};
use crate::ui::{self, manager, sticky, ThemeColors};

const DLG_CLASS: PCWSTR = w!("MiniNoteModalDialogClass");
const ALERT_CLASS: PCWSTR = w!("MiniNoteAlarmAlertClass");
static REGISTER: Once = Once::new();

const BST_CHECKED_VAL: usize = 1;
const BST_UNCHECKED_VAL: usize = 0;

#[derive(Clone, Copy)]
enum BtnVariant {
    Primary,
    Secondary,
    Danger,
}

fn ensure_classes() {
    REGISTER.call_once(|| unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc1 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(modal_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: DLG_CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            ..Default::default()
        };
        RegisterClassExW(&wc1);

        let wc2 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(alert_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: ALERT_CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc2);
    });
}

type ModalHandler = Box<dyn FnMut(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT>>;
type ModalPaint = Box<dyn Fn(HDC, RECT, u32, &ThemeColors)>;

struct ModalContext {
    handler: ModalHandler,
    custom_paint: Option<ModalPaint>,
    btn_styles: HashMap<usize, BtnVariant>,
    font: HFONT,
    font_semibold: HFONT,
    bg_brush: HBRUSH,
    card_brush: HBRUSH,
    edit_brush: HBRUSH,
    theme: ThemeColors,
    dpi: u32,
}

unsafe fn draw_modern_button(
    dis: &DRAWITEMSTRUCT,
    variant: BtnVariant,
    font: HFONT,
    canvas_bg: u32,
    th: &ThemeColors,
) {
    let pressed = (dis.itemState.0 & ODS_SELECTED.0) != 0;
    let rc = dis.rcItem;
    let text = ui::get_window_text(dis.hwndItem);

    ui::fill_solid_rect(dis.hDC, rc, canvas_bg);
    if let Some(cv) = Canvas::from_hdc(dis.hDC) {
        let inset = RECT {
            left: rc.left + 1,
            top: rc.top + 1,
            right: rc.right - 1,
            bottom: rc.bottom - 1,
        };
        match variant {
            BtnVariant::Primary => {
                let (c1, c2) = if pressed {
                    (argb(255, 0x1D4ED8), argb(255, 0x1E40AF))
                } else {
                    (argb(255, 0x3B82F6), argb(255, 0x2563EB))
                };
                cv.fill_round_rect_gradient_v(inset, 7.0, c1, c2);
            }
            BtnVariant::Secondary => {
                let bg = if pressed {
                    argb(255, th.seg_hover)
                } else {
                    argb(255, th.btn_sec_bg)
                };
                cv.fill_round_rect(inset, 7.0, bg);
                cv.stroke_round_rect(inset, 7.0, argb(255, th.btn_sec_border), 1.1);
            }
            BtnVariant::Danger => {
                let (bg, brd) = if th.dark {
                    (
                        argb(255, if pressed { 0x4C1D24 } else { 0x361A20 }),
                        argb(255, 0x7F1D1D),
                    )
                } else {
                    (
                        argb(255, if pressed { 0xFEE2E2 } else { 0xFEF2F2 }),
                        argb(255, 0xFECACA),
                    )
                };
                cv.fill_round_rect(inset, 7.0, bg);
                cv.stroke_round_rect(inset, 7.0, brd, 1.1);
            }
        }
    }

    let fg = match variant {
        BtnVariant::Primary => 0xFFFFFF,
        BtnVariant::Secondary => th.text,
        BtnVariant::Danger => {
            if th.dark {
                0xFCA5A5
            } else {
                0xDC2626
            }
        }
    };
    ui::draw_text_styled(
        dis.hDC,
        &text,
        rc,
        fg,
        font,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

unsafe extern "system" fn modal_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ModalContext;
    if !ptr.is_null() {
        let ctx = &mut *ptr;
        if msg == WM_CTLCOLORSTATIC || msg == WM_CTLCOLORBTN {
            let hdc = HDC(wparam.0 as *mut _);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, ui::rgb_to_colorref(ctx.theme.text));
            let brush = if ctx.custom_paint.is_some() {
                ctx.card_brush
            } else {
                ctx.bg_brush
            };
            return LRESULT(brush.0 as isize);
        }
        if msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORLISTBOX {
            let hdc = HDC(wparam.0 as *mut _);
            SetBkColor(hdc, ui::rgb_to_colorref(ctx.theme.input_focus_bg));
            SetTextColor(hdc, ui::rgb_to_colorref(ctx.theme.text));
            return LRESULT(ctx.edit_brush.0 as isize);
        }
        if msg == WM_DRAWITEM {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            let variant = ctx
                .btn_styles
                .get(&(dis.CtlID as usize))
                .copied()
                .unwrap_or(BtnVariant::Secondary);
            let bg = if dis.CtlID <= 4 {
                ctx.theme.canvas
            } else {
                ctx.theme.card
            };
            let f = if matches!(variant, BtnVariant::Primary) {
                ctx.font_semibold
            } else {
                ctx.font
            };
            draw_modern_button(dis, variant, f, bg, &ctx.theme);
            return LRESULT(1);
        }
        if msg == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            FillRect(hdc, &rc, ctx.bg_brush);
            if let Some(paint_fn) = &ctx.custom_paint {
                paint_fn(hdc, rc, ctx.dpi, &ctx.theme);
            }
            let _ = EndPaint(hwnd, &mut ps);
            return LRESULT(0);
        }
        if let Some(res) = (ctx.handler)(hwnd, msg, wparam, lparam) {
            return res;
        }
        if msg == WM_DESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let boxed = Box::from_raw(ptr);
            if !boxed.font.0.is_null() {
                let _ = DeleteObject(boxed.font);
            }
            if !boxed.font_semibold.0.is_null() {
                let _ = DeleteObject(boxed.font_semibold);
            }
            if !boxed.bg_brush.0.is_null() {
                let _ = DeleteObject(boxed.bg_brush);
            }
            if !boxed.card_brush.0.is_null() {
                let _ = DeleteObject(boxed.card_brush);
            }
            if !boxed.edit_brush.0.is_null() {
                let _ = DeleteObject(boxed.edit_brush);
            }
            return LRESULT(0);
        }
    }

    match msg {
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn run_modal_dialog<F>(
    owner: HWND,
    title: &str,
    logical_w: i32,
    logical_h: i32,
    btn_styles: Vec<(usize, BtnVariant)>,
    custom_paint: Option<ModalPaint>,
    build_ui: impl FnOnce(HWND, u32, HFONT, &ThemeColors),
    handler: F,
) where
    F: FnMut(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT> + 'static,
{
    ensure_classes();
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let dpi = if owner.0.is_null() {
        96
    } else {
        ui::window_dpi(owner)
    };
    let w = ui::scale_px(logical_w, dpi);
    let h = ui::scale_px(logical_h, dpi);

    let (x, y) = if !owner.0.is_null() {
        let mut orc = RECT::default();
        if windows::Win32::UI::WindowsAndMessaging::GetWindowRect(owner, &mut orc).is_ok() {
            let cx = orc.left + ((orc.right - orc.left) - w) / 2;
            let cy = orc.top + ((orc.bottom - orc.top) - h) / 2;
            let wa = ui::workarea_for_point(cx, cy);
            (
                cx.clamp(wa.left + 8, (wa.right - w - 8).max(wa.left)),
                cy.clamp(wa.top + 8, (wa.bottom - h - 8).max(wa.top)),
            )
        } else {
            (
                (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
                (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
            )
        }
    } else {
        (
            (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
        )
    };

    let theme = ui::theme_colors(ui::is_dark_mode());
    let font = ui::create_ui_font(9, dpi, false);
    let font_semibold = ui::create_ui_font_semibold(9, dpi);
    let bg_brush = CreateSolidBrush(ui::rgb_to_colorref(theme.canvas));
    let card_brush = CreateSolidBrush(ui::rgb_to_colorref(theme.card));
    let edit_brush = CreateSolidBrush(ui::rgb_to_colorref(theme.input_focus_bg));

    let ctx = Box::new(ModalContext {
        handler: Box::new(handler),
        custom_paint,
        btn_styles: btn_styles.into_iter().collect(),
        font,
        font_semibold,
        bg_brush,
        card_brush,
        edit_brush,
        theme,
        dpi,
    });
    let raw = Box::into_raw(ctx);

    let wtitle = ui::to_wide(title);
    let hwnd = match CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        DLG_CLASS,
        PCWSTR(wtitle.as_ptr()),
        WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
        x,
        y,
        w,
        h,
        owner,
        None,
        hinst,
        Some(raw as *const _),
    ) {
        Ok(hw) => hw,
        Err(_) => {
            let boxed = Box::from_raw(raw);
            let _ = DeleteObject(boxed.font);
            let _ = DeleteObject(boxed.font_semibold);
            let _ = DeleteObject(boxed.bg_brush);
            let _ = DeleteObject(boxed.card_brush);
            let _ = DeleteObject(boxed.edit_brush);
            return;
        }
    };

    ui::set_immersive_dark_titlebar(hwnd, theme.dark);
    ui::set_dwm_caption_colors(hwnd, theme.canvas, theme.text);
    build_ui(hwnd, dpi, font, &theme);

    if !owner.0.is_null() {
        let _ = EnableWindow(owner, false);
    }
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);

    let mut msg = MSG::default();
    while IsWindow(hwnd).as_bool() && GetMessageW(&mut msg, None, 0, 0).as_bool() {
        if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_ESCAPE.0 as usize {
            let _ = DestroyWindow(hwnd);
            break;
        }
        if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_RETURN.0 as usize {
            let _ = SendMessageW(hwnd, WM_COMMAND, WPARAM(1), LPARAM(0));
            continue;
        }
        if !IsDialogMessageW(hwnd, &msg).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if !owner.0.is_null() {
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
    }
}

unsafe fn mk_label(
    parent: HWND,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    d: u32,
    font: HFONT,
) -> HWND {
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let wt = ui::to_wide(text);
    let hw = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("STATIC"),
        PCWSTR(wt.as_ptr()),
        WS_CHILD | WS_VISIBLE,
        ui::scale_px(x, d),
        ui::scale_px(y, d),
        ui::scale_px(w, d),
        ui::scale_px(h, d),
        parent,
        None,
        hinst,
        None,
    )
    .unwrap_or_default();
    SendMessageW(hw, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    hw
}

unsafe fn mk_edit(
    parent: HWND,
    id: usize,
    initial: &str,
    extra_style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    d: u32,
    font: HFONT,
) -> HWND {
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let wt = ui::to_wide(initial);
    let hw = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("EDIT"),
        PCWSTR(wt.as_ptr()),
        WS_CHILD
            | WS_VISIBLE
            | WS_BORDER
            | WS_TABSTOP
            | WINDOW_STYLE(ES_AUTOHSCROLL as u32 | extra_style),
        ui::scale_px(x, d),
        ui::scale_px(y, d),
        ui::scale_px(w, d),
        ui::scale_px(h, d),
        parent,
        HMENU(id as *mut _),
        hinst,
        None,
    )
    .unwrap_or_default();
    SendMessageW(hw, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    hw
}

unsafe fn mk_btn(
    parent: HWND,
    id: usize,
    text: &str,
    style_extra: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    d: u32,
    font: HFONT,
    dark: bool,
) -> HWND {
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let wt = ui::to_wide(text);
    let hw = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        PCWSTR(wt.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style_extra),
        ui::scale_px(x, d),
        ui::scale_px(y, d),
        ui::scale_px(w, d),
        ui::scale_px(h, d),
        parent,
        HMENU(id as *mut _),
        hinst,
        None,
    )
    .unwrap_or_default();
    SendMessageW(hw, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    // In dark mode, disable classic uxtheme override on checkboxes/radios so WM_CTLCOLORSTATIC paints crisp light text!
    let is_toggle = (style_extra & 0x0F) == BS_AUTOCHECKBOX as u32
        || (style_extra & 0x0F) == BS_AUTORADIOBUTTON as u32;
    if dark && is_toggle {
        let _ = SetWindowTheme(hw, w!(""), w!(""));
    }
    hw
}

unsafe fn is_checked(hw: HWND) -> bool {
    SendMessageW(hw, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 as usize == BST_CHECKED_VAL
}

unsafe fn set_checked(hw: HWND, checked: bool) {
    SendMessageW(
        hw,
        BM_SETCHECK,
        WPARAM(if checked { BST_CHECKED_VAL } else { BST_UNCHECKED_VAL }),
        LPARAM(0),
    );
}

fn draw_card(hdc: HDC, x: i32, y: i32, w: i32, h: i32, d: u32, th: &ThemeColors) {
    if let Some(cv) = Canvas::from_hdc(hdc) {
        let rc = RECT {
            left: ui::scale_px(x, d),
            top: ui::scale_px(y, d),
            right: ui::scale_px(x + w, d),
            bottom: ui::scale_px(y + h, d),
        };
        if !th.dark {
            cv.draw_card_shadow(rc, 10.0);
        }
        cv.fill_round_rect(rc, 10.0, argb(255, th.card));
        cv.stroke_round_rect(rc, 10.0, argb(255, th.card_border), 1.0);
    }
}

// ============================================================================
// 1. Generic Single-Line Text Input Dialog
// ============================================================================

pub fn show_text_input_dialog(
    owner: HWND,
    title: &str,
    prompt: &str,
    initial: &str,
) -> Option<String> {
    let result: std::rc::Rc<RefCell<Option<String>>> = std::rc::Rc::new(RefCell::new(None));
    let edit_holder: std::rc::Rc<RefCell<HWND>> = std::rc::Rc::new(RefCell::new(HWND::default()));

    let res_c = result.clone();
    let edit_c = edit_holder.clone();
    let edit_c2 = edit_holder.clone();
    let prompt_s = prompt.to_string();
    let init_s = initial.to_string();

    unsafe {
        run_modal_dialog(
            owner,
            title,
            390,
            178,
            vec![(1, BtnVariant::Primary), (2, BtnVariant::Secondary)],
            Some(Box::new(|hdc, _rc, d, th| {
                draw_card(hdc, 14, 12, 346, 78, d, th);
            })),
            move |dlg, d, font, th| {
                mk_label(dlg, &prompt_s, 26, 22, 322, 22, d, font);
                let ed = mk_edit(dlg, 10, &init_s, 0, 26, 50, 322, 28, d, font);
                *edit_c.borrow_mut() = ed;
                mk_btn(dlg, 1, "确定", BS_OWNERDRAW as u32, 186, 102, 84, 32, d, font, th.dark);
                mk_btn(dlg, 2, "取消", BS_OWNERDRAW as u32, 276, 102, 84, 32, d, font, th.dark);
                let _ = SetFocus(ed);
            },
            move |dlg, msg, wparam, _lparam| {
                if msg == WM_COMMAND {
                    let id = wparam.0 & 0xFFFF;
                    if id == 1 {
                        let txt = ui::get_window_text(*edit_c2.borrow());
                        *res_c.borrow_mut() = Some(txt);
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    } else if id == 2 {
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                }
                None
            },
        );
    }

    let out = result.borrow().clone();
    out
}

// ============================================================================
// 2. Searchable Local System Font Picker with Real-Time Preview
// ============================================================================

pub fn show_font_picker_dialog(owner: HWND, current_font: &str) -> Option<String> {
    let all_fonts = std::rc::Rc::new(ui::enumerate_system_fonts());
    let filtered = std::rc::Rc::new(RefCell::new((*all_fonts).clone()));
    let selected = std::rc::Rc::new(RefCell::new(current_font.to_string()));
    let confirmed: std::rc::Rc<RefCell<Option<String>>> = std::rc::Rc::new(RefCell::new(None));

    let search_hw = std::rc::Rc::new(RefCell::new(HWND::default()));
    let list_hw = std::rc::Rc::new(RefCell::new(HWND::default()));

    let sel_paint = selected.clone();
    let all_h = all_fonts.clone();
    let filt_h = filtered.clone();
    let sel_h = selected.clone();
    let conf_h = confirmed.clone();
    let search_b = search_hw.clone();
    let list_b = list_hw.clone();
    let search_h = search_hw.clone();
    let list_h = list_hw.clone();
    let count_all = all_fonts.len();
    let init_sel = current_font.to_string();

    unsafe fn populate_listbox(lb: HWND, items: &[String], current: &str) {
        SendMessageW(lb, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        let mut cur_idx: Option<usize> = None;
        for (i, name) in items.iter().enumerate() {
            let w = ui::to_wide(name);
            SendMessageW(lb, LB_ADDSTRING, WPARAM(0), LPARAM(w.as_ptr() as isize));
            if name.eq_ignore_ascii_case(current) || name == current {
                cur_idx = Some(i);
            }
        }
        if let Some(i) = cur_idx {
            SendMessageW(lb, LB_SETCURSEL, WPARAM(i), LPARAM(0));
        } else if !items.is_empty() {
            SendMessageW(lb, LB_SETCURSEL, WPARAM(0), LPARAM(0));
        }
    }

    unsafe {
        run_modal_dialog(
            owner,
            "选择本机字体",
            440,
            458,
            vec![(1, BtnVariant::Primary), (2, BtnVariant::Secondary)],
            Some(Box::new(move |hdc, _rc, d, th| {
                draw_card(hdc, 14, 12, 396, 268, d, th);
                draw_card(hdc, 14, 290, 396, 74, d, th);

                // Live Preview rendered in the ACTUAL chosen system font!
                let face = sel_paint.borrow().clone();
                let f_cap = ui::create_ui_font(8, d, false);
                let f_prev = ui::create_font_named(&face, 13, d, false);
                ui::draw_text_styled(
                    hdc,
                    &format!("实时字体预览：{face}"),
                    RECT {
                        left: ui::scale_px(26, d),
                        top: ui::scale_px(298, d),
                        right: ui::scale_px(396, d),
                        bottom: ui::scale_px(318, d),
                    },
                    th.text_muted,
                    f_cap,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                ui::draw_text_styled(
                    hdc,
                    "MiniNote 轻量便签 · 字体效果 AaBbCc 123456",
                    RECT {
                        left: ui::scale_px(26, d),
                        top: ui::scale_px(320, d),
                        right: ui::scale_px(396, d),
                        bottom: ui::scale_px(358, d),
                    },
                    th.text,
                    f_prev,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                let _ = DeleteObject(f_cap);
                let _ = DeleteObject(f_prev);
            })),
            move |dlg, d, font, th| {
                mk_label(
                    dlg,
                    &format!("已读取本机 {count_all} 款字体（支持搜索过滤与实时预览）："),
                    26,
                    22,
                    372,
                    20,
                    d,
                    font,
                );
                let ed = mk_edit(dlg, 10, "", 0, 26, 46, 372, 26, d, font);
                let cue = ui::to_wide("输入关键词筛选字体，如 微软雅黑 / 楷体 / Consolas...");
                SendMessageW(ed, EM_SETCUEBANNER, WPARAM(1), LPARAM(cue.as_ptr() as isize));

                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let lb = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("LISTBOX"),
                    PCWSTR::null(),
                    WS_CHILD
                        | WS_VISIBLE
                        | WS_BORDER
                        | WS_VSCROLL
                        | WS_TABSTOP
                        | WINDOW_STYLE((LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32),
                    ui::scale_px(26, d),
                    ui::scale_px(80, d),
                    ui::scale_px(372, d),
                    ui::scale_px(188, d),
                    dlg,
                    HMENU(11 as *mut _),
                    hinst,
                    None,
                )
                .unwrap_or_default();
                SendMessageW(lb, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
                if th.dark {
                    let _ = SetWindowTheme(lb, w!("DarkMode_Explorer"), None);
                }
                populate_listbox(lb, &all_fonts, &init_sel);

                *search_b.borrow_mut() = ed;
                *list_b.borrow_mut() = lb;

                mk_btn(dlg, 1, "应用字体", BS_OWNERDRAW as u32, 224, 378, 92, 32, d, font, th.dark);
                mk_btn(dlg, 2, "取消", BS_OWNERDRAW as u32, 324, 378, 86, 32, d, font, th.dark);
                let _ = SetFocus(ed);
            },
            move |dlg, msg, wparam, _lparam| {
                if msg == WM_COMMAND {
                    let id = wparam.0 & 0xFFFF;
                    let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
                    if id == 10 && code == EN_CHANGE {
                        let q = ui::get_window_text(*search_h.borrow()).trim().to_lowercase();
                        let next_list: Vec<String> = all_h
                            .iter()
                            .filter(|f| q.is_empty() || f.to_lowercase().contains(&q))
                            .cloned()
                            .collect();
                        let cur = sel_h.borrow().clone();
                        populate_listbox(*list_h.borrow(), &next_list, &cur);
                        if let Some(first) = next_list.first() {
                            if !next_list.iter().any(|f| f == &cur) {
                                *sel_h.borrow_mut() = first.clone();
                                let _ = InvalidateRect(dlg, None, false);
                            }
                        }
                        *filt_h.borrow_mut() = next_list;
                        return Some(LRESULT(0));
                    }
                    if id == 11 && (code == LBN_SELCHANGE || code == LBN_DBLCLK) {
                        let idx = SendMessageW(*list_h.borrow(), LB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                        if idx >= 0 {
                            if let Some(name) = filt_h.borrow().get(idx as usize) {
                                *sel_h.borrow_mut() = name.clone();
                                let _ = InvalidateRect(dlg, None, false);
                                if code == LBN_DBLCLK {
                                    *conf_h.borrow_mut() = Some(name.clone());
                                    let _ = DestroyWindow(dlg);
                                }
                            }
                        }
                        return Some(LRESULT(0));
                    }
                    if id == 1 {
                        let chosen = sel_h.borrow().clone();
                        if !chosen.is_empty() {
                            *conf_h.borrow_mut() = Some(chosen);
                        }
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                    if id == 2 {
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                }
                None
            },
        );
    }

    let out = confirmed.borrow().clone();
    out
}

// ============================================================================
// 3. Password Management Dialogs (Set / Change / Remove)
// ============================================================================

pub fn show_set_password_dialog(owner: HWND, note_id: &str) {
    let nid = note_id.to_string();
    let e1: std::rc::Rc<RefCell<HWND>> = std::rc::Rc::new(RefCell::new(HWND::default()));
    let e2: std::rc::Rc<RefCell<HWND>> = std::rc::Rc::new(RefCell::new(HWND::default()));
    let e1_b = e1.clone();
    let e2_b = e2.clone();

    unsafe {
        run_modal_dialog(
            owner,
            "设置便签访问密码",
            400,
            252,
            vec![(1, BtnVariant::Primary), (2, BtnVariant::Secondary)],
            Some(Box::new(|hdc, _rc, d, th| {
                draw_card(hdc, 14, 12, 356, 146, d, th);
            })),
            move |dlg, d, font, th| {
                mk_label(
                    dlg,
                    "设置密码后，便签正文与图片将使用 Argon2id 独立加密：",
                    26,
                    24,
                    332,
                    22,
                    d,
                    font,
                );
                mk_label(dlg, "输入密码：", 26, 56, 76, 24, d, font);
                let h1 = mk_edit(dlg, 11, "", ES_PASSWORD as u32, 106, 54, 250, 26, d, font);
                mk_label(dlg, "确认密码：", 26, 94, 76, 24, d, font);
                let h2 = mk_edit(dlg, 12, "", ES_PASSWORD as u32, 106, 92, 250, 26, d, font);
                mk_label(
                    dlg,
                    "提示：请牢记密码，遗忘后无法从磁盘恢复密文。",
                    26,
                    128,
                    332,
                    20,
                    d,
                    font,
                );
                *e1_b.borrow_mut() = h1;
                *e2_b.borrow_mut() = h2;
                mk_btn(dlg, 1, "加密并锁定", BS_OWNERDRAW as u32, 180, 170, 98, 32, d, font, th.dark);
                mk_btn(dlg, 2, "取消", BS_OWNERDRAW as u32, 286, 170, 84, 32, d, font, th.dark);
                let _ = SetFocus(h1);
            },
            move |dlg, msg, wparam, _lparam| {
                if msg == WM_COMMAND {
                    let id = wparam.0 & 0xFFFF;
                    if id == 1 {
                        let p1 = ui::get_window_text(*e1.borrow());
                        let p2 = ui::get_window_text(*e2.borrow());
                        if p1.is_empty() {
                            ui::msg_error(dlg, "密码无效", "密码不能为空");
                            return Some(LRESULT(0));
                        }
                        if p1 != p2 {
                            ui::msg_error(dlg, "密码不一致", "两次输入的密码不一致，请重新输入");
                            return Some(LRESULT(0));
                        }
                        match state::with_app_mut(|a| a.set_note_password(&nid, &p1)) {
                            Ok(()) => {
                                let _ = DestroyWindow(dlg);
                            }
                            Err(e) => ui::msg_error(dlg, "设置密码失败", &e),
                        }
                        return Some(LRESULT(0));
                    } else if id == 2 {
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                }
                None
            },
        );
    }
}

pub fn show_change_password_dialog(owner: HWND, note_id: &str) {
    let nid = note_id.to_string();
    let e_old = std::rc::Rc::new(RefCell::new(HWND::default()));
    let e_new1 = std::rc::Rc::new(RefCell::new(HWND::default()));
    let e_new2 = std::rc::Rc::new(RefCell::new(HWND::default()));
    let (eo_b, en1_b, en2_b) = (e_old.clone(), e_new1.clone(), e_new2.clone());

    unsafe {
        run_modal_dialog(
            owner,
            "修改便签密码",
            400,
            254,
            vec![(1, BtnVariant::Primary), (2, BtnVariant::Secondary)],
            Some(Box::new(|hdc, _rc, d, th| {
                draw_card(hdc, 14, 12, 356, 146, d, th);
            })),
            move |dlg, d, font, th| {
                mk_label(dlg, "原密码：", 26, 30, 82, 24, d, font);
                let ho = mk_edit(dlg, 11, "", ES_PASSWORD as u32, 112, 28, 244, 26, d, font);
                mk_label(dlg, "新密码：", 26, 70, 82, 24, d, font);
                let hn1 = mk_edit(dlg, 12, "", ES_PASSWORD as u32, 112, 68, 244, 26, d, font);
                mk_label(dlg, "确认新密码：", 26, 110, 82, 24, d, font);
                let hn2 = mk_edit(dlg, 13, "", ES_PASSWORD as u32, 112, 108, 244, 26, d, font);
                *eo_b.borrow_mut() = ho;
                *en1_b.borrow_mut() = hn1;
                *en2_b.borrow_mut() = hn2;
                mk_btn(dlg, 1, "确认修改", BS_OWNERDRAW as u32, 186, 170, 92, 32, d, font, th.dark);
                mk_btn(dlg, 2, "取消", BS_OWNERDRAW as u32, 286, 170, 84, 32, d, font, th.dark);
                let _ = SetFocus(ho);
            },
            move |dlg, msg, wparam, _lparam| {
                if msg == WM_COMMAND {
                    let id = wparam.0 & 0xFFFF;
                    if id == 1 {
                        let old = ui::get_window_text(*e_old.borrow());
                        let n1 = ui::get_window_text(*e_new1.borrow());
                        let n2 = ui::get_window_text(*e_new2.borrow());
                        if n1.is_empty() {
                            ui::msg_error(dlg, "密码无效", "新密码不能为空");
                            return Some(LRESULT(0));
                        }
                        if n1 != n2 {
                            ui::msg_error(dlg, "密码不一致", "两次输入的新密码不一致");
                            return Some(LRESULT(0));
                        }
                        match state::with_app_mut(|a| a.change_note_password(&nid, &old, &n1)) {
                            Ok(()) => {
                                ui::msg_info(dlg, "MiniNote", "密码修改成功");
                                let _ = DestroyWindow(dlg);
                            }
                            Err(e) => ui::msg_error(dlg, "修改失败", &e),
                        }
                        return Some(LRESULT(0));
                    } else if id == 2 {
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                }
                None
            },
        );
    }
}

pub fn show_remove_password_dialog(owner: HWND, note_id: &str) {
    let nid = note_id.to_string();
    let e_cur = std::rc::Rc::new(RefCell::new(HWND::default()));
    let ec_b = e_cur.clone();

    unsafe {
        run_modal_dialog(
            owner,
            "解除便签密码保护",
            390,
            184,
            vec![(1, BtnVariant::Danger), (2, BtnVariant::Secondary)],
            Some(Box::new(|hdc, _rc, d, th| {
                draw_card(hdc, 14, 12, 346, 82, d, th);
            })),
            move |dlg, d, font, th| {
                mk_label(dlg, "请输入当前密码以验证并解除密码保护：", 26, 24, 322, 22, d, font);
                let hc = mk_edit(dlg, 11, "", ES_PASSWORD as u32, 26, 52, 322, 28, d, font);
                *ec_b.borrow_mut() = hc;
                mk_btn(dlg, 1, "解除密码", BS_OWNERDRAW as u32, 180, 106, 90, 32, d, font, th.dark);
                mk_btn(dlg, 2, "取消", BS_OWNERDRAW as u32, 276, 106, 84, 32, d, font, th.dark);
                let _ = SetFocus(hc);
            },
            move |dlg, msg, wparam, _lparam| {
                if msg == WM_COMMAND {
                    let id = wparam.0 & 0xFFFF;
                    if id == 1 {
                        let pwd = ui::get_window_text(*e_cur.borrow());
                        match state::with_app_mut(|a| a.remove_note_password(&nid, &pwd)) {
                            Ok(()) => {
                                let _ = DestroyWindow(dlg);
                            }
                            Err(e) => ui::msg_error(dlg, "验证失败", &e),
                        }
                        return Some(LRESULT(0));
                    } else if id == 2 {
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                }
                None
            },
        );
    }
}

// ============================================================================
// 4. Alarm Schedule Dialog (Once / Daily / Weekly Mon-Sun)
// ============================================================================

struct AlarmCtrls {
    chk_enable: HWND,
    rad_once: HWND,
    rad_daily: HWND,
    rad_weekly: HWND,
    ed_year: HWND,
    ed_month: HWND,
    ed_day: HWND,
    ed_hour: HWND,
    ed_min: HWND,
    chk_days: [HWND; 7],
    ed_msg: HWND,
    chk_sound: HWND,
}

pub fn show_alarm_dialog(owner: HWND, note_id: &str) {
    let existing = state::with_app(|a| a.find_note(note_id).and_then(|n| n.alarm.clone()));
    let now = Local::now();

    let (init_enabled, init_mode, y, mo, da, hr, mi, mask, msg_txt, sound) = match existing {
        Some(cfg) => match cfg.repeat {
            AlarmRepeat::Once {
                year,
                month,
                day,
                hour,
                minute,
            } => (cfg.enabled, 0, year, month, day, hour, minute, 0x1F, cfg.message, cfg.sound),
            AlarmRepeat::Daily { hour, minute } => (
                cfg.enabled,
                1,
                now.year(),
                now.month(),
                now.day(),
                hour,
                minute,
                0x1F,
                cfg.message,
                cfg.sound,
            ),
            AlarmRepeat::Weekly {
                days_mask,
                hour,
                minute,
            } => (
                cfg.enabled,
                2,
                now.year(),
                now.month(),
                now.day(),
                hour,
                minute,
                days_mask,
                cfg.message,
                cfg.sound,
            ),
        },
        None => {
            let plus5 = now + chrono::Duration::minutes(5);
            (
                true,
                0,
                plus5.year(),
                plus5.month(),
                plus5.day(),
                plus5.hour(),
                plus5.minute(),
                0x1F,
                String::new(),
                true,
            )
        }
    };

    let ctrls: std::rc::Rc<RefCell<Option<AlarmCtrls>>> = std::rc::Rc::new(RefCell::new(None));
    let ctrls_b = ctrls.clone();
    let nid = note_id.to_string();

    unsafe {
        run_modal_dialog(
            owner,
            "闹钟与定时提醒设置",
            468,
            378,
            vec![
                (1, BtnVariant::Primary),
                (3, BtnVariant::Danger),
                (2, BtnVariant::Secondary),
            ],
            Some(Box::new(|hdc, _rc, d, th| {
                draw_card(hdc, 14, 12, 424, 182, d, th);
                draw_card(hdc, 14, 204, 424, 80, d, th);
            })),
            move |dlg, d, font, th| {
                let chk_enable = mk_btn(
                    dlg,
                    20,
                    "启用此便签的闹钟提醒",
                    BS_AUTOCHECKBOX as u32,
                    26,
                    22,
                    220,
                    24,
                    d,
                    font,
                    th.dark,
                );
                set_checked(chk_enable, init_enabled);

                mk_label(dlg, "重复模式：", 26, 56, 72, 22, d, font);
                let rad_once = mk_btn(
                    dlg,
                    21,
                    "单次指定日期",
                    BS_AUTORADIOBUTTON as u32 | WS_GROUP.0,
                    100,
                    54,
                    108,
                    24,
                    d,
                    font,
                    th.dark,
                );
                let rad_daily = mk_btn(
                    dlg,
                    22,
                    "每天定时",
                    BS_AUTORADIOBUTTON as u32,
                    214,
                    54,
                    92,
                    24,
                    d,
                    font,
                    th.dark,
                );
                let rad_weekly = mk_btn(
                    dlg,
                    23,
                    "每周定时",
                    BS_AUTORADIOBUTTON as u32,
                    312,
                    54,
                    92,
                    24,
                    d,
                    font,
                    th.dark,
                );
                set_checked(rad_once, init_mode == 0);
                set_checked(rad_daily, init_mode == 1);
                set_checked(rad_weekly, init_mode == 2);

                mk_label(dlg, "指定日期：", 26, 92, 72, 24, d, font);
                let ed_year = mk_edit(dlg, 30, &format!("{y:04}"), ES_NUMBER as u32, 100, 90, 54, 24, d, font);
                mk_label(dlg, "年", 158, 92, 18, 22, d, font);
                let ed_month = mk_edit(dlg, 31, &format!("{mo:02}"), ES_NUMBER as u32, 178, 90, 38, 24, d, font);
                mk_label(dlg, "月", 220, 92, 18, 22, d, font);
                let ed_day = mk_edit(dlg, 32, &format!("{da:02}"), ES_NUMBER as u32, 240, 90, 38, 24, d, font);
                mk_label(dlg, "日", 282, 92, 18, 22, d, font);

                mk_label(dlg, "每周选择：", 26, 126, 72, 24, d, font);
                let mut chk_days = [HWND::default(); 7];
                for i in 0..7 {
                    let cx = 100 + (i as i32) * 46;
                    let c = mk_btn(
                        dlg,
                        40 + i,
                        WEEKDAY_NAMES[i],
                        BS_AUTOCHECKBOX as u32,
                        cx,
                        124,
                        42,
                        24,
                        d,
                        font,
                        th.dark,
                    );
                    set_checked(c, alarm::has_weekday(mask, i as u32));
                    chk_days[i] = c;
                }

                mk_label(dlg, "提醒时间：", 26, 160, 72, 24, d, font);
                let ed_hour = mk_edit(dlg, 33, &format!("{hr:02}"), ES_NUMBER as u32, 100, 158, 44, 24, d, font);
                mk_label(dlg, "时 :", 148, 160, 26, 22, d, font);
                let ed_min = mk_edit(dlg, 34, &format!("{mi:02}"), ES_NUMBER as u32, 176, 158, 44, 24, d, font);
                mk_label(dlg, "分  (24小时制)", 226, 160, 120, 22, d, font);

                mk_label(dlg, "提醒内容：", 26, 218, 72, 24, d, font);
                let ed_msg = mk_edit(dlg, 35, &msg_txt, 0, 100, 216, 322, 26, d, font);

                let chk_sound = mk_btn(
                    dlg,
                    36,
                    "触发提醒时播放提示音",
                    BS_AUTOCHECKBOX as u32,
                    100,
                    250,
                    210,
                    24,
                    d,
                    font,
                    th.dark,
                );
                set_checked(chk_sound, sound);

                mk_btn(dlg, 1, "保存闹钟", BS_OWNERDRAW as u32, 166, 298, 88, 32, d, font, th.dark);
                mk_btn(dlg, 3, "清除闹钟", BS_OWNERDRAW as u32, 262, 298, 86, 32, d, font, th.dark);
                mk_btn(dlg, 2, "取消", BS_OWNERDRAW as u32, 356, 298, 82, 32, d, font, th.dark);

                let ac = AlarmCtrls {
                    chk_enable,
                    rad_once,
                    rad_daily,
                    rad_weekly,
                    ed_year,
                    ed_month,
                    ed_day,
                    ed_hour,
                    ed_min,
                    chk_days,
                    ed_msg,
                    chk_sound,
                };
                update_alarm_enable_states(&ac);
                *ctrls_b.borrow_mut() = Some(ac);
            },
            move |dlg, msg, wparam, _lparam| {
                if msg == WM_COMMAND {
                    let id = wparam.0 & 0xFFFF;
                    if id == 21 || id == 22 || id == 23 {
                        if let Some(ac) = ctrls.borrow().as_ref() {
                            update_alarm_enable_states(ac);
                        }
                        return Some(LRESULT(0));
                    }
                    if id == 3 {
                        state::with_app_mut(|a| a.set_note_alarm(&nid, None));
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                    if id == 2 {
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                    if id == 1 {
                        let guard = ctrls.borrow();
                        let Some(ac) = guard.as_ref() else {
                            return Some(LRESULT(0));
                        };
                        let enabled = is_checked(ac.chk_enable);
                        let hour: u32 = ui::get_window_text(ac.ed_hour).trim().parse().unwrap_or(99);
                        let minute: u32 = ui::get_window_text(ac.ed_min).trim().parse().unwrap_or(99);
                        if hour > 23 || minute > 59 {
                            ui::msg_error(dlg, "时间无效", "请输入有效的小时 (0-23) 和分钟 (0-59)");
                            return Some(LRESULT(0));
                        }

                        let repeat = if is_checked(ac.rad_once) {
                            let year: i32 = ui::get_window_text(ac.ed_year).trim().parse().unwrap_or(0);
                            let month: u32 = ui::get_window_text(ac.ed_month).trim().parse().unwrap_or(0);
                            let day: u32 = ui::get_window_text(ac.ed_day).trim().parse().unwrap_or(0);
                            if chrono::NaiveDate::from_ymd_opt(year, month, day).is_none() {
                                ui::msg_error(dlg, "日期无效", "请输入有效的年、月、日");
                                return Some(LRESULT(0));
                            }
                            AlarmRepeat::Once {
                                year,
                                month,
                                day,
                                hour,
                                minute,
                            }
                        } else if is_checked(ac.rad_daily) {
                            AlarmRepeat::Daily { hour, minute }
                        } else {
                            let mut days_mask = 0u8;
                            for i in 0..7 {
                                if is_checked(ac.chk_days[i]) {
                                    days_mask |= alarm::weekday_bit(i as u32);
                                }
                            }
                            if days_mask == 0 {
                                ui::msg_error(dlg, "星期未选择", "每周定时请至少勾选一天（周一至周日）");
                                return Some(LRESULT(0));
                            }
                            AlarmRepeat::Weekly {
                                days_mask,
                                hour,
                                minute,
                            }
                        };

                        let next_fire_ts = if enabled {
                            let ts = alarm::compute_next_fire_ts(&repeat, Local::now());
                            if ts.is_none() && matches!(repeat, AlarmRepeat::Once { .. }) {
                                ui::msg_error(dlg, "时间已过", "单次提醒的日期时间必须晚于当前时间");
                                return Some(LRESULT(0));
                            }
                            ts
                        } else {
                            None
                        };

                        let cfg = AlarmConfig {
                            enabled,
                            repeat,
                            message: ui::get_window_text(ac.ed_msg).trim().to_string(),
                            sound: is_checked(ac.chk_sound),
                            next_fire_ts,
                            snooze_ts: None,
                        };
                        state::with_app_mut(|a| a.set_note_alarm(&nid, Some(cfg)));
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                }
                None
            },
        );
    }
}

unsafe fn update_alarm_enable_states(ac: &AlarmCtrls) {
    let is_once = is_checked(ac.rad_once);
    let is_weekly = is_checked(ac.rad_weekly);
    let _ = EnableWindow(ac.ed_year, is_once);
    let _ = EnableWindow(ac.ed_month, is_once);
    let _ = EnableWindow(ac.ed_day, is_once);
    for c in ac.chk_days {
        let _ = EnableWindow(c, is_weekly);
    }
}

// ============================================================================
// 5. Settings Dialog (Autostart, Dark Mode, Storage Dir, Default Font/Style)
// ============================================================================

struct SettingsCtrls {
    chk_autostart: HWND,
    rad_light: HWND,
    rad_dark: HWND,
    ed_path: HWND,
    slider_opacity: HWND,
    lbl_opacity: HWND,
    color_idx: usize,
    lbl_color: HWND,
    font_family: String,
    lbl_font: HWND,
    font_size: u16,
    lbl_font_size: HWND,
}

pub fn show_settings_dialog(owner: HWND) {
    let cur_auto = autostart::is_autostart_enabled();
    let (cur_path, cur_color, cur_op_pct, cur_dark, cur_font, cur_fsize) = state::with_app(|a| {
        let s = &a.vault.settings;
        let pct = ((s.default_opacity as f32 / 255.0) * 100.0)
            .round()
            .clamp(30.0, 100.0) as i32;
        (
            a.storage.data_dir().to_string_lossy().to_string(),
            s.default_color,
            pct,
            s.dark_mode,
            s.default_font_family.clone(),
            s.default_font_size.clamp(8, 36),
        )
    });
    let init_color_idx = COLOR_PRESETS
        .iter()
        .position(|p| p.rgb == cur_color)
        .unwrap_or(0);

    let ctrls: std::rc::Rc<RefCell<Option<SettingsCtrls>>> = std::rc::Rc::new(RefCell::new(None));
    let ctrls_b = ctrls.clone();
    let preview_color = std::rc::Rc::new(RefCell::new(COLOR_PRESETS[init_color_idx].rgb));
    let preview_c_paint = preview_color.clone();

    unsafe {
        run_modal_dialog(
            owner,
            "MiniNote 系统设置",
            552,
            494,
            vec![
                (1, BtnVariant::Primary),
                (2, BtnVariant::Secondary),
                (12, BtnVariant::Secondary),
                (13, BtnVariant::Secondary),
                (14, BtnVariant::Secondary),
                (16, BtnVariant::Secondary),
                (17, BtnVariant::Secondary),
                (18, BtnVariant::Secondary),
            ],
            Some(Box::new(move |hdc, _rc, d, th| {
                draw_card(hdc, 14, 12, 508, 80, d, th);
                draw_card(hdc, 14, 102, 508, 106, d, th);
                draw_card(hdc, 14, 218, 508, 178, d, th);
                if let Some(cv) = Canvas::from_hdc(hdc) {
                    let cx = ui::scale_px(154, d) as f32;
                    let cy = ui::scale_px(244, d) as f32;
                    let r = ui::scale_px(9, d) as f32;
                    cv.fill_circle(cx, cy, r, argb(255, *preview_c_paint.borrow()));
                    cv.stroke_circle(
                        cx,
                        cy,
                        r,
                        if th.dark { argb(90, 0xFFFFFF) } else { argb(70, 0x0F172A) },
                        1.1,
                    );
                }
            })),
            move |dlg, d, font, th| {
                // Card 1: Autostart & Theme Mode
                let chk_autostart = mk_btn(
                    dlg,
                    10,
                    "开机自启动（登录 Windows 后自动静默启动并恢复桌面便签）",
                    BS_AUTOCHECKBOX as u32,
                    26,
                    22,
                    476,
                    24,
                    d,
                    font,
                    th.dark,
                );
                set_checked(chk_autostart, cur_auto);

                mk_label(dlg, "界面外观主题：", 26, 56, 102, 22, d, font);
                let rad_light = mk_btn(
                    dlg,
                    20,
                    "浅色模式（亮调）",
                    BS_AUTORADIOBUTTON as u32 | WS_GROUP.0,
                    132,
                    54,
                    138,
                    24,
                    d,
                    font,
                    th.dark,
                );
                let rad_dark = mk_btn(
                    dlg,
                    21,
                    "暗调模式（护眼深色）",
                    BS_AUTORADIOBUTTON as u32,
                    282,
                    54,
                    174,
                    24,
                    d,
                    font,
                    th.dark,
                );
                set_checked(rad_light, !cur_dark);
                set_checked(rad_dark, cur_dark);

                // Card 2: Custom Storage Directory
                mk_label(
                    dlg,
                    "自定义数据存储路径（文字与图片均经 XChaCha20-Poly1305 加密混淆）：",
                    26,
                    114,
                    484,
                    22,
                    d,
                    font,
                );
                let ed_path = mk_edit(dlg, 11, &cur_path, ES_READONLY as u32, 26, 140, 330, 26, d, font);
                mk_btn(dlg, 12, "更改路径...", BS_OWNERDRAW as u32, 362, 138, 78, 30, d, font, th.dark);
                mk_btn(dlg, 13, "打开目录", BS_OWNERDRAW as u32, 444, 138, 66, 30, d, font, th.dark);
                mk_label(
                    dlg,
                    "提示：更换路径时可迁移当前数据；若目标已有数据，支持合并两边数据、仅切换或覆盖。",
                    26,
                    176,
                    484,
                    20,
                    d,
                    font,
                );

                // Card 3: Default Note Color, Local System Font, Default Size (10pt), Opacity
                mk_label(dlg, "新建便签默认配色：", 26, 234, 116, 22, d, font);
                let lbl_color = mk_label(
                    dlg,
                    COLOR_PRESETS[init_color_idx].name,
                    172,
                    234,
                    84,
                    22,
                    d,
                    font,
                );
                mk_btn(dlg, 14, "切换配色", BS_OWNERDRAW as u32, 262, 230, 86, 28, d, font, th.dark);

                mk_label(dlg, "默认正文字体：", 26, 272, 102, 22, d, font);
                let lbl_font = mk_label(dlg, &cur_font, 132, 272, 220, 22, d, font);
                mk_btn(dlg, 16, "选择本机字体...", BS_OWNERDRAW as u32, 362, 268, 120, 28, d, font, th.dark);

                mk_label(dlg, "默认正文字号：", 26, 308, 102, 22, d, font);
                mk_btn(dlg, 17, "A-", BS_OWNERDRAW as u32, 132, 304, 38, 26, d, font, th.dark);
                let lbl_font_size = mk_label(
                    dlg,
                    &format!("{cur_fsize} 号"),
                    178,
                    308,
                    48,
                    22,
                    d,
                    font,
                );
                mk_btn(dlg, 18, "A+", BS_OWNERDRAW as u32, 230, 304, 38, 26, d, font, th.dark);
                mk_label(dlg, "（便签内支持 Ctrl + 鼠标滚轮实时缩放）", 276, 308, 236, 22, d, font);

                let lbl_opacity = mk_label(
                    dlg,
                    &format!("新建便签默认透明度：{cur_op_pct}%"),
                    26,
                    342,
                    210,
                    20,
                    d,
                    font,
                );
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let slider_opacity = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    TRACKBAR_CLASSW,
                    PCWSTR::null(),
                    WS_CHILD | WS_VISIBLE,
                    ui::scale_px(24, d),
                    ui::scale_px(364, d),
                    ui::scale_px(340, d),
                    ui::scale_px(24, d),
                    dlg,
                    HMENU(15 as *mut _),
                    hinst,
                    None,
                )
                .unwrap_or_default();
                SendMessageW(
                    slider_opacity,
                    TBM_SETRANGE,
                    WPARAM(1),
                    LPARAM(((100u32 << 16) | 30u32) as isize),
                );
                SendMessageW(
                    slider_opacity,
                    TBM_SETPOS,
                    WPARAM(1),
                    LPARAM(cur_op_pct as isize),
                );

                mk_btn(dlg, 1, "保存设置", BS_OWNERDRAW as u32, 340, 412, 88, 32, d, font, th.dark);
                mk_btn(dlg, 2, "关闭", BS_OWNERDRAW as u32, 436, 412, 86, 32, d, font, th.dark);

                *ctrls_b.borrow_mut() = Some(SettingsCtrls {
                    chk_autostart,
                    rad_light,
                    rad_dark,
                    ed_path,
                    slider_opacity,
                    lbl_opacity,
                    color_idx: init_color_idx,
                    lbl_color,
                    font_family: cur_font,
                    lbl_font,
                    font_size: cur_fsize,
                    lbl_font_size,
                });
            },
            move |dlg, msg, wparam, _lparam| {
                if msg == WM_HSCROLL {
                    if let Some(sc) = ctrls.borrow().as_ref() {
                        let pct = SendMessageW(sc.slider_opacity, ui::TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as i32;
                        let wt = ui::to_wide(&format!("新建便签默认透明度：{pct}%"));
                        let _ = SetWindowTextW(sc.lbl_opacity, PCWSTR(wt.as_ptr()));
                    }
                    return Some(LRESULT(0));
                }
                if msg == WM_COMMAND {
                    let id = wparam.0 & 0xFFFF;
                    match id {
                        12 => {
                            if let Some(new_dir) = ui::pick_folder_dialog(dlg, "选择 MiniNote 数据存储文件夹") {
                                handle_change_storage_dir(dlg, new_dir, &ctrls);
                            }
                            return Some(LRESULT(0));
                        }
                        13 => {
                            let dir = state::with_app(|a| a.storage.data_dir().to_string_lossy().to_string());
                            let wdir = ui::to_wide(&dir);
                            let _ = ShellExecuteW(
                                dlg,
                                w!("open"),
                                PCWSTR(wdir.as_ptr()),
                                PCWSTR::null(),
                                PCWSTR::null(),
                                SW_SHOW,
                            );
                            return Some(LRESULT(0));
                        }
                        14 => {
                            if let Some(sc) = ctrls.borrow_mut().as_mut() {
                                sc.color_idx = (sc.color_idx + 1) % COLOR_PRESETS.len();
                                *preview_color.borrow_mut() = COLOR_PRESETS[sc.color_idx].rgb;
                                let wt = ui::to_wide(COLOR_PRESETS[sc.color_idx].name);
                                let _ = SetWindowTextW(sc.lbl_color, PCWSTR(wt.as_ptr()));
                                let _ = InvalidateRect(dlg, None, false);
                            }
                            return Some(LRESULT(0));
                        }
                        16 => {
                            let cur_ff = ctrls
                                .borrow()
                                .as_ref()
                                .map(|sc| sc.font_family.clone())
                                .unwrap_or_else(|| "Microsoft YaHei UI".to_string());
                            if let Some(picked) = show_font_picker_dialog(dlg, &cur_ff) {
                                if let Some(sc) = ctrls.borrow_mut().as_mut() {
                                    sc.font_family = picked.clone();
                                    let wf = ui::to_wide(&picked);
                                    let _ = SetWindowTextW(sc.lbl_font, PCWSTR(wf.as_ptr()));
                                }
                            }
                            return Some(LRESULT(0));
                        }
                        17 => {
                            if let Some(sc) = ctrls.borrow_mut().as_mut() {
                                sc.font_size = sc.font_size.saturating_sub(1).clamp(8, 36);
                                let ws = ui::to_wide(&format!("{} 号", sc.font_size));
                                let _ = SetWindowTextW(sc.lbl_font_size, PCWSTR(ws.as_ptr()));
                            }
                            return Some(LRESULT(0));
                        }
                        18 => {
                            if let Some(sc) = ctrls.borrow_mut().as_mut() {
                                sc.font_size = sc.font_size.saturating_add(1).clamp(8, 36);
                                let ws = ui::to_wide(&format!("{} 号", sc.font_size));
                                let _ = SetWindowTextW(sc.lbl_font_size, PCWSTR(ws.as_ptr()));
                            }
                            return Some(LRESULT(0));
                        }
                        1 => {
                            if let Some(sc) = ctrls.borrow().as_ref() {
                                let auto = is_checked(sc.chk_autostart);
                                if let Err(e) = autostart::set_autostart_enabled(auto) {
                                    ui::msg_error(dlg, "开机自启动设置失败", &e);
                                }
                                let dark_mode = is_checked(sc.rad_dark) && !is_checked(sc.rad_light);
                                let pct = SendMessageW(sc.slider_opacity, ui::TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as i32;
                                let alpha = ((pct as f32 / 100.0) * 255.0).round().clamp(77.0, 255.0) as u8;
                                let def_color = COLOR_PRESETS[sc.color_idx].rgb;
                                let def_font = sc.font_family.clone();
                                let def_size = sc.font_size;
                                state::with_app_mut(|a| {
                                    a.vault.settings.dark_mode = dark_mode;
                                    a.vault.settings.default_opacity = alpha;
                                    a.vault.settings.default_color = def_color;
                                    a.vault.settings.default_font_family = def_font;
                                    a.vault.settings.default_font_size = def_size;
                                    a.dirty = true;
                                });
                                let _ = state::save_now();
                                sticky::refresh_all_open_stickies();
                                manager::refresh_manager();
                            }
                            let _ = DestroyWindow(dlg);
                            return Some(LRESULT(0));
                        }
                        2 => {
                            let _ = DestroyWindow(dlg);
                            return Some(LRESULT(0));
                        }
                        _ => {}
                    }
                }
                None
            },
        );
    }
}

unsafe fn ask_existing_vault_action(owner: HWND, new_dir: &std::path::Path) -> Option<MigrationMode> {
    let result: std::rc::Rc<RefCell<Option<MigrationMode>>> = std::rc::Rc::new(RefCell::new(None));
    let res_cmd = result.clone();
    let dir_str = new_dir.to_string_lossy().to_string();

    run_modal_dialog(
        owner,
        "目标目录已有便签数据",
        540,
        292,
        vec![
            (1, BtnVariant::Primary),
            (2, BtnVariant::Secondary),
            (3, BtnVariant::Danger),
            (4, BtnVariant::Secondary),
        ],
        Some(Box::new(|hdc, _rc, d, th| {
            draw_card(hdc, 14, 12, 496, 178, d, th);
        })),
        move |dlg, d, font, th| {
            mk_label(
                dlg,
                "检测到所选目录已存在 MiniNote 数据文件 (vault.mnd)：",
                28,
                24,
                468,
                22,
                d,
                font,
            );
            mk_edit(dlg, 10, &dir_str, ES_READONLY as u32, 28, 48, 468, 24, d, font);
            mk_label(
                dlg,
                "• 合并两边数据（推荐）：保留两边全部便签、图片与分类；同名分类自动归并，相同便签自动去重，冲突便签各自保留副本，旧目录原数据保留不动。",
                28,
                84,
                468,
                38,
                d,
                font,
            );
            mk_label(
                dlg,
                "• 仅切换读取：直接加载目标目录已有数据，不改动目标目录文件。",
                28,
                128,
                468,
                22,
                d,
                font,
            );
            mk_label(
                dlg,
                "• 覆盖目标目录：用当前数据替换目标目录文件（目标旧数据将被覆盖）。",
                28,
                154,
                468,
                22,
                d,
                font,
            );

            mk_btn(dlg, 1, "合并两边数据（推荐）", BS_OWNERDRAW as u32, 14, 206, 156, 32, d, font, th.dark);
            mk_btn(dlg, 2, "仅切换读取", BS_OWNERDRAW as u32, 180, 206, 110, 32, d, font, th.dark);
            mk_btn(dlg, 3, "覆盖目标目录", BS_OWNERDRAW as u32, 300, 206, 114, 32, d, font, th.dark);
            mk_btn(dlg, 4, "取消", BS_OWNERDRAW as u32, 424, 206, 86, 32, d, font, th.dark);
        },
        move |dlg, msg, wparam, _lparam| {
            if msg == WM_COMMAND {
                match wparam.0 & 0xFFFF {
                    1 => {
                        *res_cmd.borrow_mut() = Some(MigrationMode::MergeWithNew);
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                    2 => {
                        *res_cmd.borrow_mut() = Some(MigrationMode::SwitchOnly);
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                    3 => {
                        *res_cmd.borrow_mut() = Some(MigrationMode::CopyToNew);
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                    4 => {
                        *res_cmd.borrow_mut() = None;
                        let _ = DestroyWindow(dlg);
                        return Some(LRESULT(0));
                    }
                    _ => {}
                }
            }
            None
        },
    );

    let out = *result.borrow();
    out
}

unsafe fn handle_change_storage_dir(
    dlg: HWND,
    new_dir: PathBuf,
    ctrls: &std::rc::Rc<RefCell<Option<SettingsCtrls>>>,
) {
    let cur_dir = state::with_app(|a| a.storage.data_dir().to_path_buf());
    if new_dir == cur_dir {
        return;
    }

    let mode = if StorageEngine::has_vault_at(&new_dir) {
        match ask_existing_vault_action(dlg, &new_dir) {
            Some(m) => m,
            None => return,
        }
    } else if ui::msg_confirm(
        dlg,
        "迁移数据到新目录",
        "是否将当前的加密便签与图片移动到新目录？\n\n\
        点击「是」：移动现有数据到新目录（推荐）\n\
        点击「否」：复制到新目录（保留旧目录备份）",
    ) {
        MigrationMode::MoveToNew
    } else {
        MigrationMode::CopyToNew
    };

    match state::with_app_mut(|a| a.change_data_dir(new_dir.clone(), mode)) {
        Ok((vault_replaced, merge_summary)) => {
            if let Some(sc) = ctrls.borrow().as_ref() {
                let wpath = ui::to_wide(&new_dir.to_string_lossy());
                let _ = SetWindowTextW(sc.ed_path, PCWSTR(wpath.as_ptr()));
            }
            if let Some(summary) = merge_summary {
                let new_open_ids: Vec<String> = state::with_app(|a| {
                    a.vault
                        .notes
                        .iter()
                        .filter(|n| n.is_open && !a.sticky_windows.contains_key(&n.id))
                        .map(|n| n.id.clone())
                        .collect()
                });
                for id in new_open_ids {
                    sticky::open_or_focus_sticky(&id);
                }
                manager::refresh_manager();
                ui::msg_info(
                    dlg,
                    "存储路径已更新（已合并）",
                    &format!(
                        "已将两边数据合并并切换至：\n{}\n\n\
                        • 新增目标便签：{} 条\n\
                        • 保留冲突副本：{} 条\n\
                        • 自动去重便签：{} 条\n\
                        • 新增分类：{} 个（归并同名分类：{} 个）\n\n\
                        原目录数据已完整保留，未做删除。",
                        new_dir.display(),
                        summary.added_notes,
                        summary.conflict_copies,
                        summary.deduped_notes,
                        summary.added_categories,
                        summary.merged_categories,
                    ),
                );
            } else {
                if vault_replaced {
                    sticky::close_all_sticky_windows_without_changing_open_flag();
                    sticky::open_all_saved_desktop_notes();
                }
                manager::refresh_manager();
                ui::msg_info(
                    dlg,
                    "存储路径已更新",
                    &format!("数据存储路径已切换至：\n{}", new_dir.display()),
                );
            }
        }
        Err(e) => {
            ui::msg_error(dlg, "切换路径失败", &e);
        }
    }
}

// ============================================================================
// 6. Sleek Floating Always-On-Top Alarm Alert Card (Light & Dark Aware)
// ============================================================================

struct AlertData {
    note_id: String,
    title: String,
    message: String,
    time_str: String,
    font_bold: HFONT,
    font_reg: HFONT,
    font_small: HFONT,
    theme: ThemeColors,
}

const ALERT_BTN_OPEN: usize = 601;
const ALERT_BTN_SNOOZE5: usize = 602;
const ALERT_BTN_SNOOZE15: usize = 603;
const ALERT_BTN_DISMISS: usize = 604;

pub fn show_alarm_alert_popup(fired: FiredAlarm) {
    ensure_classes();
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let dpi = 96u32;
        let w = ui::scale_px(372, dpi);
        let h = ui::scale_px(154, dpi);
        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        let wa = ui::workarea_for_point(scr_w - 10, scr_h - 10);
        let x = wa.right - w - 18;
        let y = wa.bottom - h - 18;

        let theme = ui::theme_colors(ui::is_dark_mode());
        let font_bold = ui::create_ui_font(10, dpi, true);
        let font_reg = ui::create_ui_font(9, dpi, false);
        let font_small = ui::create_ui_font(8, dpi, false);
        let data = Box::new(AlertData {
            note_id: fired.note_id,
            title: fired.title,
            message: fired.message,
            time_str: Local::now().format("%H:%M").to_string(),
            font_bold,
            font_reg,
            font_small,
            theme,
        });
        let raw = Box::into_raw(data);

        let hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            ALERT_CLASS,
            w!("MiniNote 闹钟提醒"),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            w,
            h,
            None,
            None,
            hinst,
            Some(raw as *const _),
        ) {
            Ok(hw) => hw,
            Err(_) => {
                let boxed = Box::from_raw(raw);
                let _ = DeleteObject(boxed.font_bold);
                let _ = DeleteObject(boxed.font_reg);
                let _ = DeleteObject(boxed.font_small);
                return;
            }
        };

        ui::enable_rounded_corners(hwnd);
        ui::set_dwm_border_color(hwnd, 0xF59E0B);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn alert_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            let ptr = cs.lpCreateParams as *mut AlertData;
            if !ptr.is_null() {
                let ad = &*ptr;
                let d = ui::window_dpi(hwnd);
                mk_btn(hwnd, ALERT_BTN_OPEN, "打开便签", BS_OWNERDRAW as u32, 16, 108, 86, 30, d, ad.font_reg, ad.theme.dark);
                mk_btn(hwnd, ALERT_BTN_SNOOZE5, "5分钟后", BS_OWNERDRAW as u32, 108, 108, 76, 30, d, ad.font_reg, ad.theme.dark);
                mk_btn(hwnd, ALERT_BTN_SNOOZE15, "15分钟后", BS_OWNERDRAW as u32, 190, 108, 80, 30, d, ad.font_reg, ad.theme.dark);
                mk_btn(hwnd, ALERT_BTN_DISMISS, "知道了", BS_OWNERDRAW as u32, 276, 108, 78, 30, d, ad.font_reg, ad.theme.dark);
            }
            LRESULT(0)
        }
        WM_DRAWITEM => {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const AlertData;
            if !ptr.is_null() {
                let ad = &*ptr;
                let variant = if dis.CtlID as usize == ALERT_BTN_OPEN {
                    BtnVariant::Primary
                } else {
                    BtnVariant::Secondary
                };
                draw_modern_button(dis, variant, ad.font_reg, ad.theme.card, &ad.theme);
            }
            LRESULT(1)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const AlertData;
            if !ptr.is_null() {
                let ad = &*ptr;
                let d = ui::window_dpi(hwnd);
                ui::fill_solid_rect(hdc, rc, ad.theme.card);
                if let Some(cv) = Canvas::from_hdc(hdc) {
                    cv.fill_rect(0.0, 0.0, cw as f32, ui::scale_px(4, d) as f32, argb(255, 0xF59E0B));
                    let bx = ui::scale_px(32, d) as f32;
                    let by = ui::scale_px(34, d) as f32;
                    cv.fill_circle(bx, by, ui::scale_px(16, d) as f32, argb(42, 0xF59E0B));
                    let irc = RECT {
                        left: ui::scale_px(20, d),
                        top: ui::scale_px(22, d),
                        right: ui::scale_px(44, d),
                        bottom: ui::scale_px(46, d),
                    };
                    cv.draw_icon(
                        IconKind::Bell { active: true },
                        irc,
                        argb(255, if ad.theme.dark { 0xFBBF24 } else { 0xD97706 }),
                        d,
                    );
                }

                ui::draw_text_styled(
                    hdc,
                    &ad.title,
                    RECT {
                        left: ui::scale_px(56, d),
                        top: ui::scale_px(16, d),
                        right: cw - ui::scale_px(64, d),
                        bottom: ui::scale_px(38, d),
                    },
                    ad.theme.text,
                    ad.font_bold,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                ui::draw_text_styled(
                    hdc,
                    &format!("闹钟 · {}", ad.time_str),
                    RECT {
                        left: cw - ui::scale_px(76, d),
                        top: ui::scale_px(16, d),
                        right: cw - ui::scale_px(14, d),
                        bottom: ui::scale_px(38, d),
                    },
                    if ad.theme.dark { 0xFBBF24 } else { 0xD97706 },
                    ad.font_small,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                );
                ui::draw_text_styled(
                    hdc,
                    &ad.message,
                    RECT {
                        left: ui::scale_px(56, d),
                        top: ui::scale_px(42, d),
                        right: cw - ui::scale_px(16, d),
                        bottom: ui::scale_px(96, d),
                    },
                    ad.theme.text_sec,
                    ad.font_reg,
                    DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS,
                );
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const AlertData;
            if !ptr.is_null() {
                let nid = (*ptr).note_id.clone();
                match id {
                    ALERT_BTN_OPEN => {
                        sticky::open_or_focus_sticky(&nid);
                        let _ = DestroyWindow(hwnd);
                    }
                    ALERT_BTN_SNOOZE5 => {
                        state::with_app_mut(|a| a.snooze_note_alarm(&nid, 5));
                        sticky::refresh_sticky(&nid);
                        manager::refresh_manager();
                        let _ = DestroyWindow(hwnd);
                    }
                    ALERT_BTN_SNOOZE15 => {
                        state::with_app_mut(|a| a.snooze_note_alarm(&nid, 15));
                        sticky::refresh_sticky(&nid);
                        manager::refresh_manager();
                        let _ = DestroyWindow(hwnd);
                    }
                    ALERT_BTN_DISMISS => {
                        let _ = DestroyWindow(hwnd);
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_RETURN.0 as usize || wparam.0 == VK_ESCAPE.0 as usize {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AlertData;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let boxed = Box::from_raw(ptr);
                let _ = DeleteObject(boxed.font_bold);
                let _ = DeleteObject(boxed.font_reg);
                let _ = DeleteObject(boxed.font_small);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
