pub mod dialogs;
pub mod gfx;
pub mod lightbox;
pub mod manager;
pub mod sticky;
pub mod style_popup;
pub mod tray;

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, EnumFontFamiliesExW, FillRect, GetMonitorInfoW,
    MonitorFromPoint, MonitorFromRect, SelectObject, SetBkMode, SetTextColor, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, FF_SWISS, FW_BOLD, FW_NORMAL, FW_SEMIBOLD,
    HBITMAP, HDC, HFONT, HGDIOBJ, LOGFONTW, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    OUT_DEFAULT_PRECIS, TEXTMETRICW, TRANSPARENT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER,
};
use windows::Win32::UI::Controls::Dialogs::{
    ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog,
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PICKFOLDERS,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, MessageBoxW,
    HICON, ICONINFO, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO,
    IDYES, SM_CXSCREEN, SM_CYSCREEN, WM_APP,
};

pub const WM_APP_TRAY: u32 = WM_APP + 1;
pub const WM_APP_SHOW_MANAGER: u32 = WM_APP + 2;
pub const WM_APP_REFRESH_NOTE: u32 = WM_APP + 3;
pub const WM_APP_REFRESH_MANAGER: u32 = WM_APP + 4;
/// CommCtrl.h: `#define TBM_GETPOS (WM_USER)`
pub const TBM_GETPOS: u32 = 0x0400;

#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub dark: bool,
    pub titlebar: u32,
    pub titlebar_text: u32,
    pub canvas: u32,
    pub sidebar: u32,
    pub topbar: u32,
    pub card: u32,
    pub card_hover: u32,
    pub card_border: u32,
    pub card_border_hover: u32,
    pub border: u32,
    pub divider: u32,
    pub input_bg: u32,
    pub input_focus_bg: u32,
    pub text: u32,
    pub text_sec: u32,
    pub text_muted: u32,
    pub text_subtle: u32,
    pub nav_active_bg: u32,
    pub nav_active_fg: u32,
    pub nav_hover_bg: u32,
    pub count_pill_bg: u32,
    pub count_pill_active_bg: u32,
    pub btn_sec_bg: u32,
    pub btn_sec_border: u32,
    pub btn_sec_hover: u32,
    pub popup_bg: u32,
    pub popup_border: u32,
    pub track_bg: u32,
    pub seg_bg: u32,
    pub seg_hover: u32,
}

pub fn is_dark_mode() -> bool {
    crate::state::with_app(|a| a.vault.settings.dark_mode)
}

pub fn theme_colors(dark: bool) -> ThemeColors {
    if dark {
        ThemeColors {
            dark: true,
            titlebar: 0x161A22,
            titlebar_text: 0xF1F5F9,
            canvas: 0x11141B,
            sidebar: 0x161A22,
            topbar: 0x181D26,
            card: 0x1C212C,
            card_hover: 0x222836,
            card_border: 0x2A3242,
            card_border_hover: 0x3D4960,
            border: 0x2B3344,
            divider: 0x252C3B,
            input_bg: 0x232936,
            input_focus_bg: 0x141821,
            text: 0xF1F5F9,
            text_sec: 0xCBD5E1,
            text_muted: 0x94A3B8,
            text_subtle: 0x64748B,
            nav_active_bg: 0x1E304F,
            nav_active_fg: 0x60A5FA,
            nav_hover_bg: 0x232A38,
            count_pill_bg: 0x252C3B,
            count_pill_active_bg: 0x25406B,
            btn_sec_bg: 0x232936,
            btn_sec_border: 0x374156,
            btn_sec_hover: 0x2C3446,
            popup_bg: 0x1C212C,
            popup_border: 0x354055,
            track_bg: 0x313A4C,
            seg_bg: 0x252C3B,
            seg_hover: 0x323C50,
        }
    } else {
        ThemeColors {
            dark: false,
            titlebar: 0xFFFFFF,
            titlebar_text: 0x0F172A,
            canvas: 0xF5F7FB,
            sidebar: 0xF0F3F8,
            topbar: 0xFFFFFF,
            card: 0xFFFFFF,
            card_hover: 0xFCFDFE,
            card_border: 0xE6ECF4,
            card_border_hover: 0xCBD5E1,
            border: 0xE2E8F0,
            divider: 0xDCE3EE,
            input_bg: 0xF1F5F9,
            input_focus_bg: 0xFFFFFF,
            text: 0x0F172A,
            text_sec: 0x475569,
            text_muted: 0x64748B,
            text_subtle: 0x94A3B8,
            nav_active_bg: 0xE3EEFF,
            nav_active_fg: 0x1D4ED8,
            nav_hover_bg: 0xE2E8F0,
            count_pill_bg: 0xE2E7F0,
            count_pill_active_bg: 0xCFE1FF,
            btn_sec_bg: 0xFFFFFF,
            btn_sec_border: 0xCBD5E1,
            btn_sec_hover: 0xE6EEF9,
            popup_bg: 0xFFFFFF,
            popup_border: 0xCBD5E1,
            track_bg: 0xE2E8F0,
            seg_bg: 0xF1F5F9,
            seg_hover: 0xE2E8F0,
        }
    }
}

/// Enumerates all installed TrueType/OpenType font families on this Windows PC.
pub fn enumerate_system_fonts() -> Vec<String> {
    unsafe extern "system" fn enum_proc(
        lf: *const LOGFONTW,
        _tm: *const TEXTMETRICW,
        _font_type: u32,
        lparam: LPARAM,
    ) -> i32 {
        if !lf.is_null() && lparam.0 != 0 {
            let set = &mut *(lparam.0 as *mut BTreeSet<String>);
            let raw = &(*lf).lfFaceName;
            let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            if len > 0 {
                let name = String::from_utf16_lossy(&raw[..len]);
                // Filter out vertical-writing GDI duplicates prefixed with '@'
                if !name.is_empty() && !name.starts_with('@') {
                    set.insert(name);
                }
            }
        }
        1
    }

    let mut set = BTreeSet::<String>::new();
    unsafe {
        let hdc = CreateCompatibleDC(HDC::default());
        if !hdc.0.is_null() {
            let lf = LOGFONTW {
                lfCharSet: DEFAULT_CHARSET,
                ..Default::default()
            };
            EnumFontFamiliesExW(
                hdc,
                &lf,
                Some(enum_proc),
                LPARAM(&mut set as *mut _ as isize),
                0,
            );
            let _ = DeleteDC(hdc);
        }
    }

    let mut fonts: Vec<String> = Vec::with_capacity(set.len());
    // Keep common readable defaults easy to spot at the top if installed
    for preferred in [
        "Microsoft YaHei UI",
        "微软雅黑",
        "Segoe UI",
        "宋体",
        "楷体",
        "仿宋",
        "黑体",
        "Consolas",
    ] {
        if set.remove(preferred) {
            fonts.push(preferred.to_string());
        }
    }
    fonts.extend(set);
    if fonts.is_empty() {
        fonts.push("Microsoft YaHei UI".to_string());
    }
    fonts
}

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn rgb_to_colorref(rgb: u32) -> COLORREF {
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    COLORREF((b << 16) | (g << 8) | r)
}

pub fn colorref_to_rgb(c: COLORREF) -> u32 {
    let r = c.0 & 0xFF;
    let g = (c.0 >> 8) & 0xFF;
    let b = (c.0 >> 16) & 0xFF;
    (r << 16) | (g << 8) | b
}

pub fn window_dpi(hwnd: HWND) -> u32 {
    unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 { 96 } else { d }
    }
}

pub fn scale_px(px: i32, dpi: u32) -> i32 {
    ((px as f32) * (dpi as f32) / 96.0).round() as i32
}

pub fn create_ui_font(pt: i32, dpi: u32, bold: bool) -> HFONT {
    create_font_named_weight(
        "Microsoft YaHei UI",
        pt,
        dpi,
        if bold { FW_BOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
    )
}

pub fn create_ui_font_semibold(pt: i32, dpi: u32) -> HFONT {
    create_font_named_weight("Microsoft YaHei UI", pt, dpi, FW_SEMIBOLD.0 as i32)
}

pub fn create_font_named(face: &str, pt: i32, dpi: u32, bold: bool) -> HFONT {
    create_font_named_weight(
        face,
        pt,
        dpi,
        if bold { FW_BOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
    )
}

fn create_font_named_weight(face_name: &str, pt: i32, dpi: u32, weight: i32) -> HFONT {
    unsafe {
        let height = -((pt as f32) * (dpi as f32) / 72.0).round() as i32;
        let face = to_wide(face_name);
        let mut face_arr = [0u16; 32];
        let copy_len = face.len().min(31);
        face_arr[..copy_len].copy_from_slice(&face[..copy_len]);
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            PCWSTR(face_arr.as_ptr()),
        )
    }
}

pub fn enable_rounded_corners(hwnd: HWND) {
    unsafe {
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of_val(&pref) as u32,
        );
    }
}

pub fn set_immersive_dark_titlebar(hwnd: HWND, dark: bool) {
    unsafe {
        let val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &val as *const _ as *const _,
            std::mem::size_of_val(&val) as u32,
        );
    }
}

pub fn set_dwm_caption_colors(hwnd: HWND, bg_rgb: u32, text_rgb: u32) {
    unsafe {
        let bg = rgb_to_colorref(bg_rgb).0;
        let fg = rgb_to_colorref(text_rgb).0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            &bg as *const _ as *const _,
            std::mem::size_of_val(&bg) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR,
            &fg as *const _ as *const _,
            std::mem::size_of_val(&fg) as u32,
        );
    }
}

pub fn set_dwm_border_color(hwnd: HWND, border_rgb: u32) {
    unsafe {
        let col = rgb_to_colorref(border_rgb).0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &col as *const _ as *const _,
            std::mem::size_of_val(&col) as u32,
        );
    }
}

pub fn get_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

pub fn fill_solid_rect(hdc: HDC, rect: RECT, rgb: u32) {
    unsafe {
        let brush = CreateSolidBrush(rgb_to_colorref(rgb));
        FillRect(hdc, &rect, brush);
        let _ = DeleteObject(brush);
    }
}

pub fn draw_text_styled(
    hdc: HDC,
    text: &str,
    mut rect: RECT,
    rgb: u32,
    font: HFONT,
    flags: DRAW_TEXT_FORMAT,
) {
    unsafe {
        let old_font = SelectObject(hdc, HGDIOBJ(font.0));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, rgb_to_colorref(rgb));
        let mut wide = to_wide(text);
        if !wide.is_empty() {
            wide.pop(); // remove trailing NUL for slice len
        }
        DrawTextW(hdc, &mut wide, &mut rect, flags);
        SelectObject(hdc, old_font);
    }
}

/// Convert decoded RGBA image bytes (PNG/JPEG/etc.) into a GDI HBITMAP (top-down 32-bit BGRA).
pub fn create_hbitmap_from_encoded(encoded: &[u8]) -> Option<(HBITMAP, u32, u32)> {
    let img = image::load_from_memory(encoded).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let bmp = create_hbitmap_from_rgba(rgba.as_raw(), w, h)?;
    Some((bmp, w, h))
}

pub fn create_hbitmap_from_rgba(rgba: &[u8], w: u32, h: u32) -> Option<HBITMAP> {
    if w == 0 || h == 0 {
        return None;
    }
    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: w * h * 4,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default(); 1],
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hdc = CreateCompatibleDC(HDC::default());
        let hbmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let _ = DeleteDC(hdc);
        if bits.is_null() {
            let _ = DeleteObject(hbmp);
            return None;
        }
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        for i in 0..(w * h) as usize {
            let r = rgba[i * 4];
            let g = rgba[i * 4 + 1];
            let b = rgba[i * 4 + 2];
            let a = rgba[i * 4 + 3];
            // Composite over white if semi-transparent for clean GDI StretchBlt
            let af = a as u16;
            let inv = 255 - af;
            dst[i * 4] = ((b as u16 * af + 255 * inv) / 255) as u8;
            dst[i * 4 + 1] = ((g as u16 * af + 255 * inv) / 255) as u8;
            dst[i * 4 + 2] = ((r as u16 * af + 255 * inv) / 255) as u8;
            dst[i * 4 + 3] = 255;
        }
        Some(hbmp)
    }
}

/// Ensures a saved window rectangle is visible on at least one active monitor.
pub fn clamp_window_to_workarea(x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    unsafe {
        let rect = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let hmon = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let wa = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        };
        let cw = w.clamp(220, (wa.right - wa.left).max(260));
        let ch = h.clamp(180, (wa.bottom - wa.top).max(220));
        let cx = x.clamp(wa.left, (wa.right - cw).max(wa.left));
        let cy = y.clamp(wa.top, (wa.bottom - ch).max(wa.top));
        (cx, cy, cw, ch)
    }
}

pub fn workarea_for_point(x: i32, y: i32) -> RECT {
    unsafe {
        let pt = windows::Win32::Foundation::POINT { x, y };
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        }
    }
}

/// Runtime crisp sticky-note HICON for system tray & window titles.
pub fn create_app_hicon(size: i32) -> HICON {
    unsafe {
        let s = size as f32;
        let margin = (s * 0.08).max(1.0);
        let fold = s * 0.28;
        let header_h = s * 0.24;

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: (size * size * 4) as u32,
                ..Default::default()
            },
            bmiColors: [Default::default(); 1],
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hdc = CreateCompatibleDC(HDC::default());
        let color_bmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            .unwrap_or_default();
        if !bits.is_null() {
            let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
            for row in 0..size as usize {
                let y = row as f32 + 0.5;
                for col in 0..size as usize {
                    let x = col as f32 + 0.5;
                    let in_rect =
                        x >= margin && x <= s - margin && y >= margin && y <= s - margin;
                    let dx_br = (s - margin) - x;
                    let dy_br = (s - margin) - y;
                    let in_cut = dx_br + dy_br < fold;
                    let (r, g, b, a) = if !in_rect || in_cut {
                        (0, 0, 0, 0)
                    } else if dx_br < fold && dy_br < fold {
                        (230, 185, 58, 255)
                    } else if y < margin + header_h {
                        (244, 193, 66, 255)
                    } else {
                        let line1 = (y - (margin + header_h + s * 0.16)).abs() < (s * 0.05)
                            && x > margin + s * 0.14
                            && x < s - margin - s * 0.16;
                        let line2 = (y - (margin + header_h + s * 0.36)).abs() < (s * 0.05)
                            && x > margin + s * 0.14
                            && x < s - margin - s * 0.30;
                        if line1 || line2 {
                            (182, 146, 70, 255)
                        } else {
                            (255, 245, 194, 255)
                        }
                    };
                    let idx = (row * size as usize + col) * 4;
                    dst[idx] = b;
                    dst[idx + 1] = g;
                    dst[idx + 2] = r;
                    dst[idx + 3] = a;
                }
            }
        }
        let mask_bmp = CreateCompatibleBitmap(hdc, size, size);
        let _ = DeleteDC(hdc);

        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color_bmp);
        let _ = DeleteObject(mask_bmp);
        icon
    }
}

pub fn pick_custom_color(owner: HWND, current_rgb: u32) -> Option<u32> {
    unsafe {
        static mut CUSTOM_COLORS: [COLORREF; 16] = [COLORREF(0x00FFFFFF); 16];
        let mut cc = CHOOSECOLORW {
            lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: owner,
            rgbResult: rgb_to_colorref(current_rgb),
            lpCustColors: std::ptr::addr_of_mut!(CUSTOM_COLORS) as *mut COLORREF,
            Flags: CC_FULLOPEN | CC_RGBINIT,
            ..Default::default()
        };
        if ChooseColorW(&mut cc).as_bool() {
            Some(colorref_to_rgb(cc.rgbResult))
        } else {
            None
        }
    }
}

pub fn pick_folder_dialog(owner: HWND, title: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        let _ = dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let wtitle = to_wide(title);
        let _ = dialog.SetTitle(PCWSTR(wtitle.as_ptr()));
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let psz: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = psz.to_string().ok()?;
        CoTaskMemFree(Some(psz.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn pick_image_file_dialog(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        let _ = dialog.SetOptions(opts | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM);
        let wtitle = to_wide("选择要插入的图片");
        let _ = dialog.SetTitle(PCWSTR(wtitle.as_ptr()));
        let name = to_wide("图片文件 (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)");
        let spec = to_wide("*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif");
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        }];
        let _ = dialog.SetFileTypes(&filters);
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let psz: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = psz.to_string().ok()?;
        CoTaskMemFree(Some(psz.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn save_image_file_dialog(owner: HWND, default_name: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        let _ = dialog.SetOptions(opts | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM);
        let wname = to_wide(default_name);
        let _ = dialog.SetFileName(PCWSTR(wname.as_ptr()));
        let f_name = to_wide("PNG 图片 (*.png)");
        let f_spec = to_wide("*.png");
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(f_name.as_ptr()),
            pszSpec: PCWSTR(f_spec.as_ptr()),
        }];
        let _ = dialog.SetFileTypes(&filters);
        let ext = to_wide("png");
        let _ = dialog.SetDefaultExtension(PCWSTR(ext.as_ptr()));
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let psz: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = psz.to_string().ok()?;
        CoTaskMemFree(Some(psz.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn msg_info(owner: HWND, title: &str, text: &str) {
    unsafe {
        let wt = to_wide(title);
        let wx = to_wide(text);
        MessageBoxW(owner, PCWSTR(wx.as_ptr()), PCWSTR(wt.as_ptr()), MB_OK | MB_ICONINFORMATION);
    }
}

pub fn msg_error(owner: HWND, title: &str, text: &str) {
    unsafe {
        let wt = to_wide(title);
        let wx = to_wide(text);
        MessageBoxW(owner, PCWSTR(wx.as_ptr()), PCWSTR(wt.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

pub fn msg_confirm(owner: HWND, title: &str, text: &str) -> bool {
    unsafe {
        let wt = to_wide(title);
        let wx = to_wide(text);
        MessageBoxW(
            owner,
            PCWSTR(wx.as_ptr()),
            PCWSTR(wt.as_ptr()),
            MB_YESNO | MB_ICONQUESTION,
        ) == IDYES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerate_local_windows_fonts() {
        let fonts = enumerate_system_fonts();
        assert!(!fonts.is_empty());
        assert!(fonts.iter().all(|f| !f.starts_with('@') && !f.is_empty()));
        assert!(fonts.len() >= 5, "expected multiple installed Windows fonts, got {}", fonts.len());
    }
}

