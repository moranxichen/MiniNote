use std::ptr;

use windows::Win32::Foundation::{BOOL, RECT};
use windows::Win32::Graphics::Gdi::{HBITMAP, HDC, HPALETTE};
use windows::Win32::Graphics::GdiPlus::{
    CombineModeReplace, FillModeWinding, GdipAddPathArc, GdipClosePathFigure,
    GdipCreateBitmapFromHBITMAP, GdipCreateFromHDC, GdipCreateLineBrushFromRect, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePath,
    GdipDeletePen, GdipDisposeImage, GdipDrawArc, GdipDrawEllipse, GdipDrawImageRectI,
    GdipDrawLine, GdipDrawLines, GdipDrawPath, GdipFillEllipse, GdipFillPath, GdipFillPolygon,
    GdipFillRectangle, GdipResetClip, GdipSetClipPath, GdipSetInterpolationMode,
    GdipSetPenEndCap, GdipSetPenLineJoin, GdipSetPenStartCap, GdipSetPixelOffsetMode,
    GdipSetSmoothingMode, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpBitmap, GpBrush,
    GpGraphics, GpImage, GpLineGradient, GpPath, GpPen, GpSolidFill,
    InterpolationModeHighQualityBicubic, LineCapRound, LineJoinRound,
    LinearGradientModeHorizontal, LinearGradientModeVertical, PixelOffsetModeHighQuality, PointF,
    RectF, SmoothingModeAntiAlias, UnitPixel, WrapModeTileFlipXY,
};

/// Compose ARGB u32 (0xAARRGGBB) from alpha (0..=255) and 0xRRGGBB.
#[inline]
pub const fn argb(alpha: u8, rgb: u32) -> u32 {
    ((alpha as u32) << 24) | (rgb & 0x00FF_FFFF)
}

/// RAII guard for process-wide GDI+ initialization.
pub struct GdiPlusGuard {
    token: usize,
}

impl GdiPlusGuard {
    pub fn start() -> Self {
        let mut token: usize = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: BOOL(0),
            SuppressExternalCodecs: BOOL(0),
        };
        unsafe {
            let _ = GdiplusStartup(&mut token, &input, ptr::null_mut());
        }
        Self { token }
    }
}

impl Drop for GdiPlusGuard {
    fn drop(&mut self) {
        if self.token != 0 {
            unsafe {
                GdiplusShutdown(self.token);
            }
        }
    }
}

/// High-quality anti-aliased GDI+ drawing surface over an existing HDC.
pub struct Canvas {
    g: *mut GpGraphics,
}

impl Canvas {
    pub fn from_hdc(hdc: HDC) -> Option<Self> {
        let mut g: *mut GpGraphics = ptr::null_mut();
        unsafe {
            GdipCreateFromHDC(hdc, &mut g);
            if g.is_null() {
                return None;
            }
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
            GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
        }
        Some(Self { g })
    }

    unsafe fn make_round_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        let mut path: *mut GpPath = ptr::null_mut();
        GdipCreatePath(FillModeWinding, &mut path);
        if path.is_null() {
            return ptr::null_mut();
        }
        let max_r = (w.min(h) * 0.5).max(0.5);
        let rad = r.clamp(0.5, max_r);
        let d = rad * 2.0;
        GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        path
    }

    unsafe fn make_pen(color: u32, width: f32) -> *mut GpPen {
        let mut pen: *mut GpPen = ptr::null_mut();
        GdipCreatePen1(color, width, UnitPixel, &mut pen);
        if !pen.is_null() {
            GdipSetPenStartCap(pen, LineCapRound);
            GdipSetPenEndCap(pen, LineCapRound);
            GdipSetPenLineJoin(pen, LineJoinRound);
        }
        pen
    }

    pub fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        unsafe {
            let mut br: *mut GpSolidFill = ptr::null_mut();
            GdipCreateSolidFill(color, &mut br);
            if !br.is_null() {
                GdipFillRectangle(self.g, br as *mut GpBrush, x, y, w, h);
                GdipDeleteBrush(br as *mut GpBrush);
            }
        }
    }

    pub fn fill_round_rect(&self, rc: RECT, radius: f32, color: u32) {
        let w = (rc.right - rc.left) as f32;
        let h = (rc.bottom - rc.top) as f32;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        unsafe {
            let path = Self::make_round_path(rc.left as f32, rc.top as f32, w, h, radius);
            if path.is_null() {
                return;
            }
            let mut br: *mut GpSolidFill = ptr::null_mut();
            GdipCreateSolidFill(color, &mut br);
            if !br.is_null() {
                GdipFillPath(self.g, br as *mut GpBrush, path);
                GdipDeleteBrush(br as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_round_rect_gradient_v(&self, rc: RECT, radius: f32, c1: u32, c2: u32) {
        let w = (rc.right - rc.left) as f32;
        let h = (rc.bottom - rc.top) as f32;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        unsafe {
            let path = Self::make_round_path(rc.left as f32, rc.top as f32, w, h, radius);
            if path.is_null() {
                return;
            }
            let rf = RectF {
                X: rc.left as f32,
                Y: rc.top as f32,
                Width: w,
                Height: h,
            };
            let mut br: *mut GpLineGradient = ptr::null_mut();
            GdipCreateLineBrushFromRect(
                &rf,
                c1,
                c2,
                LinearGradientModeVertical,
                WrapModeTileFlipXY,
                &mut br,
            );
            if !br.is_null() {
                GdipFillPath(self.g, br as *mut GpBrush, path);
                GdipDeleteBrush(br as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_round_rect_gradient_h(&self, rc: RECT, radius: f32, c1: u32, c2: u32) {
        let w = (rc.right - rc.left) as f32;
        let h = (rc.bottom - rc.top) as f32;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        unsafe {
            let path = Self::make_round_path(rc.left as f32, rc.top as f32, w, h, radius);
            if path.is_null() {
                return;
            }
            let rf = RectF {
                X: rc.left as f32,
                Y: rc.top as f32,
                Width: w,
                Height: h,
            };
            let mut br: *mut GpLineGradient = ptr::null_mut();
            GdipCreateLineBrushFromRect(
                &rf,
                c1,
                c2,
                LinearGradientModeHorizontal,
                WrapModeTileFlipXY,
                &mut br,
            );
            if !br.is_null() {
                GdipFillPath(self.g, br as *mut GpBrush, path);
                GdipDeleteBrush(br as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn stroke_round_rect(&self, rc: RECT, radius: f32, color: u32, width: f32) {
        let inset = width * 0.5;
        let x = rc.left as f32 + inset;
        let y = rc.top as f32 + inset;
        let w = (rc.right - rc.left) as f32 - width;
        let h = (rc.bottom - rc.top) as f32 - width;
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        unsafe {
            let path = Self::make_round_path(x, y, w, h, radius);
            if path.is_null() {
                return;
            }
            let pen = Self::make_pen(color, width);
            if !pen.is_null() {
                GdipDrawPath(self.g, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    /// Subtle multi-pass soft drop shadow beneath elevated cards.
    pub fn draw_card_shadow(&self, rc: RECT, radius: f32) {
        for (spread, dy, a) in [(4, 3, 7u8), (2, 2, 11u8), (1, 1, 14u8)] {
            let sr = RECT {
                left: rc.left - spread,
                top: rc.top + dy - spread / 2,
                right: rc.right + spread,
                bottom: rc.bottom + dy + spread,
            };
            self.fill_round_rect(sr, radius + spread as f32, argb(a, 0x0F172A));
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, color: u32) {
        unsafe {
            let mut br: *mut GpSolidFill = ptr::null_mut();
            GdipCreateSolidFill(color, &mut br);
            if !br.is_null() {
                GdipFillEllipse(self.g, br as *mut GpBrush, cx - r, cy - r, r * 2.0, r * 2.0);
                GdipDeleteBrush(br as *mut GpBrush);
            }
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, color: u32, width: f32) {
        unsafe {
            let pen = Self::make_pen(color, width);
            if !pen.is_null() {
                GdipDrawEllipse(self.g, pen, cx - r, cy - r, r * 2.0, r * 2.0);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        unsafe {
            let pen = Self::make_pen(color, width);
            if !pen.is_null() {
                GdipDrawLine(self.g, pen, x1, y1, x2, y2);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_lines(&self, pts: &[PointF], color: u32, width: f32) {
        if pts.len() < 2 {
            return;
        }
        unsafe {
            let pen = Self::make_pen(color, width);
            if !pen.is_null() {
                GdipDrawLines(self.g, pen, pts.as_ptr(), pts.len() as i32);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn fill_polygon(&self, pts: &[PointF], color: u32) {
        if pts.len() < 3 {
            return;
        }
        unsafe {
            let mut br: *mut GpSolidFill = ptr::null_mut();
            GdipCreateSolidFill(color, &mut br);
            if !br.is_null() {
                GdipFillPolygon(self.g, br as *mut GpBrush, pts.as_ptr(), pts.len() as i32, FillModeWinding);
                GdipDeleteBrush(br as *mut GpBrush);
            }
        }
    }

    pub fn draw_arc(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start_deg: f32,
        sweep_deg: f32,
        color: u32,
        width: f32,
    ) {
        unsafe {
            let pen = Self::make_pen(color, width);
            if !pen.is_null() {
                GdipDrawArc(self.g, pen, x, y, w, h, start_deg, sweep_deg);
                GdipDeletePen(pen);
            }
        }
    }

    /// High-quality bicubic image thumbnail clipped inside a smooth rounded rectangle.
    pub fn draw_hbitmap_rounded(
        &self,
        hbmp: HBITMAP,
        src_w: i32,
        src_h: i32,
        dest: RECT,
        radius: f32,
    ) {
        let dw = (dest.right - dest.left) as f32;
        let dh = (dest.bottom - dest.top) as f32;
        if src_w <= 0 || src_h <= 0 || dw <= 1.0 || dh <= 1.0 {
            return;
        }
        let scale = (dw / src_w as f32).min(dh / src_h as f32);
        let draw_w = (src_w as f32 * scale).round().max(1.0) as i32;
        let draw_h = (src_h as f32 * scale).round().max(1.0) as i32;
        let dx = dest.left + ((dest.right - dest.left) - draw_w) / 2;
        let dy = dest.top + ((dest.bottom - dest.top) - draw_h) / 2;

        unsafe {
            let mut gp_bmp: *mut GpBitmap = ptr::null_mut();
            GdipCreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), &mut gp_bmp);
            if gp_bmp.is_null() {
                return;
            }
            let path = Self::make_round_path(dest.left as f32, dest.top as f32, dw, dh, radius);
            if !path.is_null() {
                GdipSetClipPath(self.g, path, CombineModeReplace);
            }
            GdipDrawImageRectI(self.g, gp_bmp as *mut GpImage, dx, dy, draw_w, draw_h);
            if !path.is_null() {
                GdipResetClip(self.g);
                GdipDeletePath(path);
            }
            GdipDisposeImage(gp_bmp as *mut GpImage);
        }
    }

    // ========================================================================
    // Crisp Fluent-style Vector Icons (normalized 16x16 coordinate space)
    // ========================================================================

    pub fn draw_icon(&self, icon: IconKind, rc: RECT, color: u32, dpi: u32) {
        let cx = (rc.left + rc.right) as f32 * 0.5;
        let cy = (rc.top + rc.bottom) as f32 * 0.5;
        let s = (dpi as f32 / 96.0).max(1.0);
        let sw = (1.55 * s).max(1.3);

        match icon {
            IconKind::Plus => {
                let r = 4.8 * s;
                self.draw_line(cx - r, cy, cx + r, cy, color, sw);
                self.draw_line(cx, cy - r, cx, cy + r, color, sw);
            }
            IconKind::Close => {
                let r = 4.0 * s;
                self.draw_line(cx - r, cy - r, cx + r, cy + r, color, sw);
                self.draw_line(cx + r, cy - r, cx - r, cy + r, color, sw);
            }
            IconKind::Pin { filled } => {
                // Classic sleek 45-degree pushpin
                let pts = [
                    PointF { X: cx - 0.5 * s, Y: cy - 5.2 * s },
                    PointF { X: cx + 4.8 * s, Y: cy + 0.1 * s },
                    PointF { X: cx + 2.0 * s, Y: cy + 1.4 * s },
                    PointF { X: cx + 0.2 * s, Y: cy + 3.2 * s },
                    PointF { X: cx - 3.6 * s, Y: cy - 0.6 * s },
                    PointF { X: cx - 1.8 * s, Y: cy - 2.4 * s },
                ];
                if filled {
                    self.fill_polygon(&pts, color);
                } else {
                    let closed = [pts[0], pts[1], pts[2], pts[3], pts[4], pts[5], pts[0]];
                    self.draw_lines(&closed, color, sw * 0.9);
                }
                // Needle tip
                self.draw_line(cx - 1.7 * s, cy + 1.3 * s, cx - 5.2 * s, cy + 4.8 * s, color, sw);
            }
            IconKind::Image => {
                let hw = 6.2 * s;
                let hh = 5.0 * s;
                let frame = RECT {
                    left: (cx - hw).round() as i32,
                    top: (cy - hh).round() as i32,
                    right: (cx + hw).round() as i32,
                    bottom: (cy + hh).round() as i32,
                };
                self.stroke_round_rect(frame, 2.2 * s, color, sw * 0.95);
                self.fill_circle(cx - 2.6 * s, cy - 1.7 * s, 1.15 * s, color);
                let mt = [
                    PointF { X: cx - 4.8 * s, Y: cy + 3.6 * s },
                    PointF { X: cx - 1.2 * s, Y: cy + 0.2 * s },
                    PointF { X: cx + 1.2 * s, Y: cy + 2.2 * s },
                    PointF { X: cx + 3.0 * s, Y: cy + 0.6 * s },
                    PointF { X: cx + 4.9 * s, Y: cy + 3.6 * s },
                ];
                self.draw_lines(&mt, color, sw * 0.9);
            }
            IconKind::Palette { swatch_rgb } => {
                self.stroke_circle(cx, cy, 5.8 * s, color, sw * 0.95);
                self.fill_circle(cx, cy, 3.3 * s, argb(255, swatch_rgb));
                self.stroke_circle(cx, cy, 3.3 * s, argb(70, 0x000000), 0.9 * s);
            }
            IconKind::Bell { active } => {
                // Bell dome
                self.draw_arc(
                    cx - 4.3 * s,
                    cy - 5.2 * s,
                    8.6 * s,
                    8.4 * s,
                    180.0,
                    180.0,
                    color,
                    sw,
                );
                let sides = [
                    PointF { X: cx - 4.3 * s, Y: cy - 1.0 * s },
                    PointF { X: cx - 5.3 * s, Y: cy + 2.8 * s },
                    PointF { X: cx + 5.3 * s, Y: cy + 2.8 * s },
                    PointF { X: cx + 4.3 * s, Y: cy - 1.0 * s },
                ];
                self.draw_lines(&sides, color, sw);
                self.draw_arc(
                    cx - 1.6 * s,
                    cy + 2.8 * s,
                    3.2 * s,
                    2.6 * s,
                    0.0,
                    180.0,
                    color,
                    sw * 0.9,
                );
                if active {
                    self.fill_circle(cx + 4.5 * s, cy - 4.2 * s, 2.1 * s, argb(255, 0xF59E0B));
                }
            }
            IconKind::Lock { unlocked } => {
                let body = RECT {
                    left: (cx - 4.8 * s).round() as i32,
                    top: (cy - 0.5 * s).round() as i32,
                    right: (cx + 4.8 * s).round() as i32,
                    bottom: (cy + 5.5 * s).round() as i32,
                };
                self.stroke_round_rect(body, 2.0 * s, color, sw);
                if unlocked {
                    self.draw_arc(
                        cx - 3.0 * s,
                        cy - 5.8 * s,
                        6.0 * s,
                        5.8 * s,
                        180.0,
                        135.0,
                        color,
                        sw,
                    );
                    self.draw_line(cx - 3.0 * s, cy - 3.0 * s, cx - 3.0 * s, cy - 0.4 * s, color, sw);
                } else {
                    self.draw_arc(
                        cx - 3.0 * s,
                        cy - 5.4 * s,
                        6.0 * s,
                        5.8 * s,
                        180.0,
                        180.0,
                        color,
                        sw,
                    );
                    self.draw_line(cx - 3.0 * s, cy - 2.6 * s, cx - 3.0 * s, cy - 0.4 * s, color, sw);
                    self.draw_line(cx + 3.0 * s, cy - 2.6 * s, cx + 3.0 * s, cy - 0.4 * s, color, sw);
                }
                self.fill_circle(cx, cy + 2.5 * s, 1.15 * s, color);
            }
            IconKind::List => {
                let hw = 5.2 * s;
                for dy in [-3.4 * s, 0.0, 3.4 * s] {
                    self.draw_line(cx - hw, cy + dy, cx + hw, cy + dy, color, sw);
                }
            }
            IconKind::Search => {
                let r = 4.2 * s;
                self.stroke_circle(cx - 1.2 * s, cy - 1.2 * s, r, color, sw);
                self.draw_line(cx + 2.0 * s, cy + 2.0 * s, cx + 5.4 * s, cy + 5.4 * s, color, sw * 1.1);
            }
            IconKind::Settings => {
                self.stroke_circle(cx, cy, 2.3 * s, color, sw * 0.95);
                self.stroke_circle(cx, cy, 5.0 * s, color, sw * 0.85);
                for k in 0..6 {
                    let ang = (k as f32) * std::f32::consts::FRAC_PI_3;
                    let x1 = cx + ang.cos() * 4.9 * s;
                    let y1 = cy + ang.sin() * 4.9 * s;
                    let x2 = cx + ang.cos() * 6.4 * s;
                    let y2 = cy + ang.sin() * 6.4 * s;
                    self.draw_line(x1, y1, x2, y2, color, sw);
                }
            }
            IconKind::AllNotes => {
                let gap = 1.6 * s;
                let sz = 4.2 * s;
                for (dx, dy) in [(-sz - gap * 0.5, -sz - gap * 0.5), (gap * 0.5, -sz - gap * 0.5), (-sz - gap * 0.5, gap * 0.5), (gap * 0.5, gap * 0.5)] {
                    let r = RECT {
                        left: (cx + dx).round() as i32,
                        top: (cy + dy).round() as i32,
                        right: (cx + dx + sz).round() as i32,
                        bottom: (cy + dy + sz).round() as i32,
                    };
                    self.stroke_round_rect(r, 1.5 * s, color, sw * 0.9);
                }
            }
            IconKind::Desktop => {
                let scr = RECT {
                    left: (cx - 6.0 * s).round() as i32,
                    top: (cy - 5.0 * s).round() as i32,
                    right: (cx + 6.0 * s).round() as i32,
                    bottom: (cy + 2.6 * s).round() as i32,
                };
                self.stroke_round_rect(scr, 1.8 * s, color, sw * 0.95);
                self.draw_line(cx, cy + 2.6 * s, cx, cy + 5.2 * s, color, sw);
                self.draw_line(cx - 3.2 * s, cy + 5.2 * s, cx + 3.2 * s, cy + 5.2 * s, color, sw);
            }
            IconKind::Check => {
                let pts = [
                    PointF { X: cx - 4.2 * s, Y: cy + 0.2 * s },
                    PointF { X: cx - 1.2 * s, Y: cy + 3.2 * s },
                    PointF { X: cx + 4.5 * s, Y: cy - 3.0 * s },
                ];
                self.draw_lines(&pts, color, sw * 1.15);
            }
            IconKind::ResizeGrip => {
                for (dx, dy) in [(0.0, 0.0), (-4.0, 0.0), (0.0, -4.0)] {
                    self.fill_circle(cx + dx * s, cy + dy * s, 1.15 * s, color);
                }
            }
            IconKind::Logo => {
                let sz = (rc.right - rc.left).min(rc.bottom - rc.top) as f32;
                let pad = sz * 0.08;
                let r = RECT {
                    left: (rc.left as f32 + pad).round() as i32,
                    top: (rc.top as f32 + pad).round() as i32,
                    right: (rc.right as f32 - pad).round() as i32,
                    bottom: (rc.bottom as f32 - pad).round() as i32,
                };
                self.fill_round_rect_gradient_v(r, sz * 0.22, argb(255, 0xFDE047), argb(255, 0xF59E0B));
                // Inner subtle note lines
                let lx1 = r.left as f32 + sz * 0.20;
                let lx2 = r.right as f32 - sz * 0.20;
                let lx3 = r.right as f32 - sz * 0.34;
                let y1 = r.top as f32 + sz * 0.36;
                let y2 = r.top as f32 + sz * 0.54;
                self.draw_line(lx1, y1, lx2, y1, argb(190, 0x78350F), (sz * 0.085).max(1.4));
                self.draw_line(lx1, y2, lx3, y2, argb(160, 0x78350F), (sz * 0.085).max(1.4));
            }
            IconKind::BulletList => {
                // Multi-level bullet list cue: top-level dot + nested sub-dot + top-level dot
                let ys = [cy - 3.8 * s, cy, cy + 3.8 * s];
                let indents = [0.0, 2.2 * s, 0.0];
                for i in 0..3 {
                    let dx = cx - 5.2 * s + indents[i];
                    self.fill_circle(dx, ys[i], 1.15 * s, color);
                    self.draw_line(dx + 2.6 * s, ys[i], cx + 5.4 * s, ys[i], color, sw * 0.9);
                }
            }
            IconKind::NumberList => {
                // Ordered list: crisp "1" & "2" strokes on left + horizontal lines on right
                // Tiny '1'
                self.draw_line(cx - 4.4 * s, cy - 4.6 * s, cx - 4.4 * s, cy - 1.4 * s, color, sw * 0.85);
                self.draw_line(cx - 5.2 * s, cy - 3.8 * s, cx - 4.4 * s, cy - 4.6 * s, color, sw * 0.8);
                // Tiny nested 'a'/dot marker on middle row
                self.stroke_circle(cx - 3.4 * s, cy + 0.5 * s, 1.1 * s, color, sw * 0.75);
                // Tiny bottom marker
                self.draw_line(cx - 5.2 * s, cy + 3.8 * s, cx - 3.6 * s, cy + 3.8 * s, color, sw * 0.85);
                // 3 lines
                self.draw_line(cx - 1.4 * s, cy - 3.4 * s, cx + 5.4 * s, cy - 3.4 * s, color, sw * 0.9);
                self.draw_line(cx - 0.2 * s, cy + 0.4 * s, cx + 5.4 * s, cy + 0.4 * s, color, sw * 0.9);
                self.draw_line(cx - 1.4 * s, cy + 3.8 * s, cx + 5.4 * s, cy + 3.8 * s, color, sw * 0.9);
            }
            IconKind::IndentInc => {
                // Right chevron '>' on left + indented middle lines
                let arrow = [
                    PointF { X: cx - 5.4 * s, Y: cy - 2.4 * s },
                    PointF { X: cx - 3.0 * s, Y: cy },
                    PointF { X: cx - 5.4 * s, Y: cy + 2.4 * s },
                ];
                self.draw_lines(&arrow, color, sw * 0.9);
                self.draw_line(cx - 5.2 * s, cy - 4.4 * s, cx + 5.4 * s, cy - 4.4 * s, color, sw * 0.85);
                self.draw_line(cx - 0.6 * s, cy - 1.4 * s, cx + 5.4 * s, cy - 1.4 * s, color, sw * 0.85);
                self.draw_line(cx - 0.6 * s, cy + 1.4 * s, cx + 5.4 * s, cy + 1.4 * s, color, sw * 0.85);
                self.draw_line(cx - 5.2 * s, cy + 4.4 * s, cx + 5.4 * s, cy + 4.4 * s, color, sw * 0.85);
            }
            IconKind::IndentDec => {
                // Left chevron '<' on left + lines
                let arrow = [
                    PointF { X: cx - 3.0 * s, Y: cy - 2.4 * s },
                    PointF { X: cx - 5.4 * s, Y: cy },
                    PointF { X: cx - 3.0 * s, Y: cy + 2.4 * s },
                ];
                self.draw_lines(&arrow, color, sw * 0.9);
                self.draw_line(cx - 5.2 * s, cy - 4.4 * s, cx + 5.4 * s, cy - 4.4 * s, color, sw * 0.85);
                self.draw_line(cx - 0.6 * s, cy - 1.4 * s, cx + 5.4 * s, cy - 1.4 * s, color, sw * 0.85);
                self.draw_line(cx - 0.6 * s, cy + 1.4 * s, cx + 5.4 * s, cy + 1.4 * s, color, sw * 0.85);
                self.draw_line(cx - 5.2 * s, cy + 4.4 * s, cx + 5.4 * s, cy + 4.4 * s, color, sw * 0.85);
            }
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        if !self.g.is_null() {
            unsafe {
                GdipDeleteGraphics(self.g);
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum IconKind {
    Plus,
    Close,
    Pin { filled: bool },
    Image,
    Palette { swatch_rgb: u32 },
    Bell { active: bool },
    Lock { unlocked: bool },
    List,
    Search,
    Settings,
    AllNotes,
    Desktop,
    Check,
    ResizeGrip,
    Logo,
    BulletList,
    NumberList,
    IndentInc,
    IndentDec,
}
