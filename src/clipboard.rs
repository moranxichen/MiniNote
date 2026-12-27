use std::io::Cursor;
use std::path::Path;

use image::{DynamicImage, ImageFormat, RgbaImage};
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_BITFIELDS, BI_RGB};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

pub struct DecodedImage {
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Encode any DynamicImage into normalized PNG bytes.
pub fn encode_png(img: &DynamicImage) -> Result<DecodedImage, String> {
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(rgba)
        .write_to(&mut buf, ImageFormat::Png)
        .map_err(|e| format!("PNG 编码失败: {e}"))?;
    Ok(DecodedImage {
        png_bytes: buf.into_inner(),
        width,
        height,
    })
}

/// Load and normalize an image file from disk.
pub fn load_image_from_path(path: &Path) -> Result<DecodedImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取图片文件失败: {e}"))?;
    let img = image::load_from_memory(&bytes).map_err(|e| format!("不支持的图片格式: {e}"))?;
    encode_png(&img)
}

pub fn is_supported_image_ext(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif")
    )
}

/// Attempts to read one or more images from the Windows clipboard.
/// Priority: registered "PNG" format -> CF_DIBV5 -> CF_DIB -> CF_HDROP (image files).
/// Returns Ok(empty) if clipboard does not contain an image.
pub fn read_clipboard_images(owner: HWND) -> Result<Vec<DecodedImage>, String> {
    unsafe {
        let cf_png = RegisterClipboardFormatW(w!("PNG"));
        let has_png = cf_png != 0 && IsClipboardFormatAvailable(cf_png).is_ok();
        let has_dibv5 = IsClipboardFormatAvailable(CF_DIBV5).is_ok();
        let has_dib = IsClipboardFormatAvailable(CF_DIB).is_ok();
        let has_hdrop = IsClipboardFormatAvailable(CF_HDROP).is_ok();

        if !has_png && !has_dibv5 && !has_dib && !has_hdrop {
            return Ok(Vec::new());
        }

        if OpenClipboard(owner).is_err() {
            return Ok(Vec::new());
        }

        let result = (|| -> Result<Vec<DecodedImage>, String> {
            // 1. Registered PNG format (lossless with alpha from Snipping Tool, browsers, etc.)
            if has_png {
                if let Ok(handle) = GetClipboardData(cf_png) {
                    if let Some(raw) = copy_hglobal_bytes(handle) {
                        if let Ok(img) = image::load_from_memory(&raw) {
                            return Ok(vec![encode_png(&img)?]);
                        }
                    }
                }
            }

            // 2. CF_DIBV5 or CF_DIB (Windows screenshots, Paint, Office)
            for fmt in [CF_DIBV5, CF_DIB] {
                if IsClipboardFormatAvailable(fmt).is_ok() {
                    if let Ok(handle) = GetClipboardData(fmt) {
                        if let Some(raw) = copy_hglobal_bytes(handle) {
                            if let Ok(img) = decode_dib(&raw) {
                                return Ok(vec![encode_png(&img)?]);
                            }
                        }
                    }
                }
            }

            // 3. CF_HDROP (copied image files from File Explorer)
            if has_hdrop {
                if let Ok(handle) = GetClipboardData(CF_HDROP) {
                    let hdrop = HDROP(handle.0);
                    let count = DragQueryFileW(hdrop, u32::MAX, None);
                    let mut imgs = Vec::new();
                    for i in 0..count.min(16) {
                        let len = DragQueryFileW(hdrop, i, None) as usize;
                        if len == 0 {
                            continue;
                        }
                        let mut buf = vec![0u16; len + 1];
                        DragQueryFileW(hdrop, i, Some(&mut buf));
                        let path_str = String::from_utf16_lossy(&buf[..len]);
                        let path = Path::new(&path_str);
                        if is_supported_image_ext(path) {
                            if let Ok(decoded) = load_image_from_path(path) {
                                imgs.push(decoded);
                            }
                        }
                    }
                    if !imgs.is_empty() {
                        return Ok(imgs);
                    }
                }
            }

            Ok(Vec::new())
        })();

        let _ = CloseClipboard();
        result
    }
}

/// Read plain Unicode text from Windows clipboard.
pub fn read_clipboard_text(owner: HWND) -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
            return None;
        }
        if OpenClipboard(owner).is_err() {
            return None;
        }
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|handle| {
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let max_u16 = GlobalSize(hglobal) / 2;
            let mut len = 0;
            while len < max_u16 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let s = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Some(s)
        });
        let _ = CloseClipboard();
        text
    }
}

/// Write a PNG image to the Windows clipboard as both PNG and CF_DIB (so it pastes into any app).
pub fn write_image_to_clipboard(owner: HWND, png_bytes: &[u8]) -> Result<(), String> {
    let img = image::load_from_memory(png_bytes).map_err(|e| format!("解析图片失败: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();

    // Build 32-bit bottom-up CF_DIB
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w as i32,
        biHeight: h as i32,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: w * h * 4,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    let hdr_bytes = unsafe {
        std::slice::from_raw_parts(
            &header as *const BITMAPINFOHEADER as *const u8,
            std::mem::size_of::<BITMAPINFOHEADER>(),
        )
    };
    let mut dib = Vec::with_capacity(hdr_bytes.len() + (w * h * 4) as usize);
    dib.extend_from_slice(hdr_bytes);
    for y in (0..h).rev() {
        for x in 0..w {
            let p = rgba.get_pixel(x, y);
            dib.push(p[2]);
            dib.push(p[1]);
            dib.push(p[0]);
            dib.push(p[3]);
        }
    }

    unsafe {
        OpenClipboard(owner).map_err(|e| format!("打开剪贴板失败: {e}"))?;
        let _ = EmptyClipboard();

        let cf_png = RegisterClipboardFormatW(w!("PNG"));
        if cf_png != 0 {
            if let Some(hg) = alloc_hglobal(png_bytes) {
                let _ = SetClipboardData(cf_png, HANDLE(hg.0));
            }
        }
        if let Some(hg) = alloc_hglobal(&dib) {
            let _ = SetClipboardData(CF_DIB, HANDLE(hg.0));
        }

        let _ = CloseClipboard();
    }
    Ok(())
}

unsafe fn copy_hglobal_bytes(handle: HANDLE) -> Option<Vec<u8>> {
    let hglobal = HGLOBAL(handle.0);
    let size = GlobalSize(hglobal);
    if size == 0 {
        return None;
    }
    let ptr = GlobalLock(hglobal) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
    let _ = GlobalUnlock(hglobal);
    Some(bytes)
}

unsafe fn alloc_hglobal(bytes: &[u8]) -> Option<HGLOBAL> {
    let hg = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
    let ptr = GlobalLock(hg) as *mut u8;
    if ptr.is_null() {
        return None;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    let _ = GlobalUnlock(hg);
    Some(hg)
}

/// Decodes Windows CF_DIB / CF_DIBV5 memory into a DynamicImage.
fn decode_dib(dib: &[u8]) -> Result<DynamicImage, String> {
    if dib.len() < 40 {
        return Err("DIB header too small".to_string());
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().unwrap()) as usize;
    if header_size < 40 || dib.len() < header_size {
        return Err("Invalid DIB header size".to_string());
    }
    let width = i32::from_le_bytes(dib[4..8].try_into().unwrap());
    let height_raw = i32::from_le_bytes(dib[8..12].try_into().unwrap());
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().unwrap());
    let compression = u32::from_le_bytes(dib[16..20].try_into().unwrap());
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().unwrap()) as usize;

    if width <= 0 || height_raw == 0 || width > 16384 || height_raw.unsigned_abs() > 16384 {
        return Err("Invalid DIB dimensions".to_string());
    }
    let w = width as u32;
    let h = height_raw.unsigned_abs();
    let top_down = height_raw < 0;

    // For standard 24/32-bit BI_RGB or BI_BITFIELDS, decode directly cleanly.
    if (bit_count == 32 || bit_count == 24)
        && (compression == BI_RGB.0 || compression == BI_BITFIELDS.0)
    {
        let extra_masks = if header_size == 40 && compression == BI_BITFIELDS.0 {
            12usize
        } else {
            0usize
        };
        let palette_bytes = if bit_count <= 8 {
            (if clr_used == 0 { 1 << bit_count } else { clr_used }) * 4
        } else {
            clr_used * 4
        };
        let pixel_offset = header_size + extra_masks + palette_bytes;
        let row_stride = (((w as usize * bit_count as usize) + 31) / 32) * 4;
        if dib.len() < pixel_offset + row_stride * h as usize {
            return Err("Truncated DIB pixel data".to_string());
        }

        // Check if 32-bit DIB has any non-zero alpha (some apps leave alpha=0 on opaque screenshots!)
        let mut has_alpha = false;
        if bit_count == 32 {
            for y in 0..h as usize {
                let row = &dib[pixel_offset + y * row_stride..pixel_offset + (y + 1) * row_stride];
                for x in 0..w as usize {
                    if row[x * 4 + 3] != 0 {
                        has_alpha = true;
                        break;
                    }
                }
                if has_alpha {
                    break;
                }
            }
        }

        let mut out = RgbaImage::new(w, h);
        for y in 0..h {
            let src_y = if top_down { y } else { h - 1 - y } as usize;
            let row = &dib[pixel_offset + src_y * row_stride..pixel_offset + (src_y + 1) * row_stride];
            for x in 0..w {
                let xi = x as usize;
                let (r, g, b, a) = if bit_count == 32 {
                    let b = row[xi * 4];
                    let g = row[xi * 4 + 1];
                    let r = row[xi * 4 + 2];
                    let a = if has_alpha { row[xi * 4 + 3] } else { 255 };
                    (r, g, b, a)
                } else {
                    let b = row[xi * 3];
                    let g = row[xi * 3 + 1];
                    let r = row[xi * 3 + 2];
                    (r, g, b, 255)
                };
                out.put_pixel(x, y, image::Rgba([r, g, b, a]));
            }
        }
        return Ok(DynamicImage::ImageRgba8(out));
    }

    // Fallback: wrap DIB with a 14-byte BMP file header and let `image` crate decode paletted/RLE BMPs.
    let palette_entries = if bit_count <= 8 {
        if clr_used == 0 {
            1usize << bit_count
        } else {
            clr_used
        }
    } else {
        clr_used
    };
    let pixel_offset = (14 + header_size + palette_entries * 4) as u32;
    let file_size = (14 + dib.len()) as u32;
    let mut bmp = Vec::with_capacity(file_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);

    image::load_from_memory_with_format(&bmp, ImageFormat::Bmp)
        .map_err(|e| format!("BMP 解码失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_32bit_opaque_zero_alpha_dib() {
        // Simulate a 2x2 bottom-up 32-bit BI_RGB screenshot where Windows left alpha=0
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
        dib.extend_from_slice(&2i32.to_le_bytes()); // biWidth
        dib.extend_from_slice(&2i32.to_le_bytes()); // biHeight (bottom-up)
        dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        dib.extend_from_slice(&16u32.to_le_bytes()); // biSizeImage
        dib.extend_from_slice(&[0u8; 16]); // remaining header fields
        // Row 1 (bottom): blue, green (BGRA with alpha=0)
        dib.extend_from_slice(&[255, 0, 0, 0, 0, 255, 0, 0]);
        // Row 0 (top): red, white
        dib.extend_from_slice(&[0, 0, 255, 0, 255, 255, 255, 0]);

        let img = decode_dib(&dib).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (2, 2));
        // Top-left pixel should be opaque red (255, 0, 0, 255)
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        // Bottom-left pixel should be opaque blue (0, 0, 255, 255)
        assert_eq!(img.get_pixel(0, 1).0, [0, 0, 255, 255]);
    }
}

