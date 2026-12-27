#![windows_subsystem = "windows"]

mod alarm;
mod autostart;
mod clipboard;
mod crypto;
mod model;
mod state;
mod storage;
mod ui;

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_BAR_CLASSES, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, GetMessageW, PostMessageW, TranslateMessage, MSG,
};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Single-instance guard (bypassable via MININOTE_ALLOW_MULTI=1 for isolated tests)
        let allow_multi = std::env::var("MININOTE_ALLOW_MULTI").as_deref() == Ok("1");
        let mutex = if allow_multi {
            Err(windows::core::Error::empty())
        } else {
            let m = CreateMutexW(None, true, w!("Local\\MiniNoteSingleInstanceMutex_v1"));
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(existing) = FindWindowW(ui::tray::HOST_CLASS_NAME, None) {
                    if !existing.0.is_null() {
                        let _ = PostMessageW(existing, ui::WM_APP_SHOW_MANAGER, WPARAM(0), LPARAM(0));
                    }
                }
                if let Ok(h) = m {
                    let _ = CloseHandle(h);
                }
                return;
            }
            m
        };

        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _gdip = ui::gfx::GdiPlusGuard::start();

        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_BAR_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);

        // Load RichEdit 5.0 (Msftedit.dll)
        let _ = LoadLibraryW(w!("Msftedit.dll"));

        if let Err(e) = state::init_app() {
            ui::msg_error(HWND::default(), "MiniNote 初始化失败", &e);
            CoUninitialize();
            if let Ok(h) = mutex {
                let _ = CloseHandle(h);
            }
            return;
        }

        let is_autostart = std::env::args().any(|a| a == "--autostart");

        if let Err(e) = ui::tray::create_host_window() {
            ui::msg_error(HWND::default(), "MiniNote 启动失败", &e);
            CoUninitialize();
            return;
        }

        if let Err(e) = ui::manager::create_manager_window(!is_autostart) {
            ui::msg_error(HWND::default(), "MiniNote 启动失败", &e);
            CoUninitialize();
            return;
        }

        // Restore all desktop sticky notes that were left open
        ui::sticky::open_all_saved_desktop_notes();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        state::flush_if_dirty();
        CoUninitialize();
        if let Ok(h) = mutex {
            let _ = CloseHandle(h);
        }
    }
}
