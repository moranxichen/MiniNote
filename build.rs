use std::fs;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=build.rs");

    let out_dir = std::env::var("OUT_DIR").unwrap();
    let ico_path = Path::new(&out_dir).join("mininote.ico");
    generate_app_ico(&ico_path).expect("failed to generate app icon");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap());
        res.set_manifest_file("assets/app.manifest");
        res.set("ProductName", "MiniNote");
        res.set("FileDescription", "MiniNote - Lightweight Encrypted Desktop Sticky Notes");
        res.compile().expect("failed to compile Windows resources");
    }
}

/// Generates a clean multi-size sticky-note .ico (32x32 + 16x16) with folded corner and warm amber look.
fn generate_app_ico(path: &Path) -> std::io::Result<()> {
    let img32 = render_sticky_icon_bmp(32);
    let img16 = render_sticky_icon_bmp(16);

    let mut ico = Vec::new();
    // ICONDIR
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
    ico.extend_from_slice(&2u16.to_le_bytes()); // count = 2

    let header_size = 6 + 16 * 2;
    let offset1 = header_size as u32;
    let offset2 = offset1 + img32.len() as u32;

    // Entry 1: 32x32
    ico.push(32);
    ico.push(32);
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(img32.len() as u32).to_le_bytes());
    ico.extend_from_slice(&offset1.to_le_bytes());

    // Entry 2: 16x16
    ico.push(16);
    ico.push(16);
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(img16.len() as u32).to_le_bytes());
    ico.extend_from_slice(&offset2.to_le_bytes());

    ico.extend_from_slice(&img32);
    ico.extend_from_slice(&img16);

    fs::write(path, ico)
}

fn render_sticky_icon_bmp(size: usize) -> Vec<u8> {
    let mut dib = Vec::new();
    // BITMAPINFOHEADER (40 bytes)
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(size as i32).to_le_bytes());
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // height * 2 (XOR + AND mask)
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&((size * size * 4) as u32).to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    let s = size as f32;
    let margin = (s * 0.08).max(1.0);
    let fold = s * 0.28;
    let header_h = s * 0.24;

    // Bottom-up BGRA pixels
    for row in (0..size).rev() {
        let y = row as f32 + 0.5;
        for col in 0..size {
            let x = col as f32 + 0.5;

            let in_rect = x >= margin && x <= s - margin && y >= margin && y <= s - margin;
            let dx_br = (s - margin) - x;
            let dy_br = (s - margin) - y;
            let in_cut = dx_br + dy_br < fold;

            let (r, g, b, a) = if !in_rect || in_cut {
                (0u8, 0u8, 0u8, 0u8)
            } else {
                // Folded corner triangle
                let in_fold = dx_br < fold && dy_br < fold;
                if in_fold {
                    (230, 185, 58, 255)
                } else if y < margin + header_h {
                    // Warm amber header bar
                    (244, 193, 66, 255)
                } else {
                    // Soft cream-yellow sticky note body with subtle lines
                    let line1 = (y - (margin + header_h + s * 0.16)).abs() < (s * 0.045)
                        && x > margin + s * 0.14
                        && x < s - margin - s * 0.16;
                    let line2 = (y - (margin + header_h + s * 0.34)).abs() < (s * 0.045)
                        && x > margin + s * 0.14
                        && x < s - margin - s * 0.30;
                    let line3 = (y - (margin + header_h + s * 0.52)).abs() < (s * 0.045)
                        && x > margin + s * 0.14
                        && x < s - margin - s * 0.40;
                    if line1 || line2 || line3 {
                        (182, 146, 70, 255)
                    } else {
                        (255, 245, 194, 255)
                    }
                }
            };
            dib.push(b);
            dib.push(g);
            dib.push(r);
            dib.push(a);
        }
    }

    // AND mask (1 bit per pixel, padded to 4-byte rows)
    let mask_row_bytes = ((size + 31) / 32) * 4;
    dib.resize(dib.len() + mask_row_bytes * size, 0u8);
    dib
}
