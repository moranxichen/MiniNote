use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, GetCursorPos, KillTimer, PostMessageW, PostQuitMessage,
    RegisterClassExW, SetForegroundWindow, SetTimer, TrackPopupMenu, HICON, MB_ICONEXCLAMATION,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WM_COMMAND, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_NULL, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_OVERLAPPED,
};

use crate::autostart;
use crate::state;
use crate::ui::{self, dialogs, manager, sticky, WM_APP_SHOW_MANAGER, WM_APP_TRAY};

pub const HOST_CLASS_NAME: PCWSTR = w!("MiniNoteHostWindowClass");
const TRAY_UID: u32 = 1001;
const TIMER_ALARM: usize = 1;
const TIMER_AUTOSAVE: usize = 2;

const CMD_OPEN_MANAGER: usize = 2001;
const CMD_NEW_NOTE: usize = 2002;
const CMD_SHOW_ALL: usize = 2003;
const CMD_HIDE_ALL: usize = 2004;
const CMD_LOCK_ALL: usize = 2005;
const CMD_TOGGLE_AUTOSTART: usize = 2006;
const CMD_SETTINGS: usize = 2007;
const CMD_EXIT: usize = 2008;

thread_local! {
    static TRAY_ICON: std::cell::Cell<HICON> = const { std::cell::Cell::new(HICON(std::ptr::null_mut())) };
}

pub fn create_host_window() -> Result<HWND, String> {
    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: HOST_CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            HOST_CLASS_NAME,
            w!("MiniNoteHost"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
        .map_err(|e| format!("创建后台宿主窗口失败: {e}"))?;

        state::with_app_mut(|app| {
            app.host_hwnd = hwnd;
        });

        add_tray_icon(hwnd);
        SetTimer(hwnd, TIMER_ALARM, 1000, None);
        SetTimer(hwnd, TIMER_AUTOSAVE, 800, None);
        Ok(hwnd)
    }
}

fn add_tray_icon(hwnd: HWND) {
    unsafe {
        let icon = ui::create_app_hicon(32);
        TRAY_ICON.with(|c| c.set(icon));

        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        let tip = ui::to_wide("MiniNote - 轻量加密桌面便签");
        let len = tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..len].copy_from_slice(&tip[..len]);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        TRAY_ICON.with(|c| {
            let icon = c.get();
            if !icon.0.is_null() {
                let _ = DestroyIcon(icon);
                c.set(HICON(std::ptr::null_mut()));
            }
        });
    }
}

pub fn show_tray_notification(title: &str, body: &str) {
    let hwnd = state::with_app(|a| a.host_hwnd);
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        let wt = ui::to_wide(title);
        let tlen = wt.len().min(nid.szInfoTitle.len() - 1);
        nid.szInfoTitle[..tlen].copy_from_slice(&wt[..tlen]);

        let wb = ui::to_wide(body);
        let blen = wb.len().min(nid.szInfo.len() - 1);
        nid.szInfo[..blen].copy_from_slice(&wb[..blen]);

        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn show_tray_menu(hwnd: HWND) {
    unsafe {
        let menu = match CreatePopupMenu() {
            Ok(m) => m,
            Err(_) => return,
        };
        let auto_checked = if autostart::is_autostart_enabled() {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };

        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_MANAGER, w!("打开便签管理列表"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_NEW_NOTE, w!("新建桌面便签"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW_ALL, w!("显示所有桌面便签"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_HIDE_ALL, w!("隐藏所有桌面便签"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_LOCK_ALL, w!("锁定所有加密便签"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING | auto_checked,
            CMD_TOGGLE_AUTOSTART,
            w!("开机自启动"),
        );
        let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS, w!("设置..."));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, w!("退出 MiniNote"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

pub fn exit_application() {
    state::flush_if_dirty();
    let (host, mgr, stickies) = state::with_app(|app| {
        let s: Vec<HWND> = app.sticky_windows.values().copied().collect();
        (app.host_hwnd, app.manager_hwnd, s)
    });
    unsafe {
        for h in stickies {
            let _ = DestroyWindow(h);
        }
        if !mgr.0.is_null() {
            let _ = DestroyWindow(mgr);
        }
        if !host.0.is_null() {
            remove_tray_icon(host);
            let _ = DestroyWindow(host);
        }
        PostQuitMessage(0);
    }
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    manager::show_or_focus_manager();
                }
                WM_RBUTTONUP => {
                    show_tray_menu(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_SHOW_MANAGER => {
            manager::show_or_focus_manager();
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            match cmd {
                CMD_OPEN_MANAGER => manager::show_or_focus_manager(),
                CMD_NEW_NOTE => {
                    let id = state::with_app_mut(|a| a.create_note(None));
                    sticky::open_or_focus_sticky(&id);
                    manager::refresh_manager();
                }
                CMD_SHOW_ALL => {
                    sticky::open_all_notes_on_desktop();
                    manager::refresh_manager();
                }
                CMD_HIDE_ALL => {
                    sticky::hide_all_desktop_notes();
                    manager::refresh_manager();
                }
                CMD_LOCK_ALL => {
                    let locked_ids = state::with_app_mut(|a| a.lock_all_notes());
                    for id in locked_ids {
                        sticky::refresh_sticky(&id);
                    }
                    manager::refresh_manager();
                    show_tray_notification("MiniNote", "已锁定所有密码保护便签");
                }
                CMD_TOGGLE_AUTOSTART => {
                    let next = !autostart::is_autostart_enabled();
                    if let Err(e) = autostart::set_autostart_enabled(next) {
                        ui::msg_error(hwnd, "开机自启动设置失败", &e);
                    }
                }
                CMD_SETTINGS => {
                    let owner = state::with_app(|a| a.manager_hwnd);
                    dialogs::show_settings_dialog(owner);
                }
                CMD_EXIT => {
                    exit_application();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_ALARM => {
                    let fired = state::with_app_mut(|a| a.poll_due_alarms());
                    for item in fired {
                        if item.sound {
                            let ok = PlaySoundW(
                                w!("SystemNotification"),
                                None,
                                SND_ALIAS | SND_ASYNC,
                            )
                            .as_bool();
                            if !ok {
                                let _ = MessageBeep(MB_ICONEXCLAMATION);
                            }
                        }
                        show_tray_notification(&format!("⏰ 便签提醒：{}", item.title), &item.message);
                        dialogs::show_alarm_alert_popup(item);
                        manager::refresh_manager();
                    }
                }
                TIMER_AUTOSAVE => {
                    state::flush_if_dirty();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_QUERYENDSESSION => {
            state::flush_if_dirty();
            LRESULT(1)
        }
        WM_ENDSESSION => {
            state::flush_if_dirty();
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_ALARM);
            let _ = KillTimer(hwnd, TIMER_AUTOSAVE);
            remove_tray_icon(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
