//! Smooth shapes (GDI+) and text (GDI).

use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, DrawTextW, FillRect, SelectObject, SetBkMode, SetTextColor,
    DRAW_TEXT_FORMAT, HDC, HFONT, TRANSPARENT,
};
use windows_sys::Win32::Graphics::GdiPlus::*;

/// 0xRRGGBB
pub type Color = u32;

fn argb(color: Color) -> u32 {
    0xff00_0000 | color
}

/// GDI wants the bytes the other way round.
pub fn colorref(c: Color) -> u32 {
    (c & 0xff) << 16 | (c & 0xff00) | c >> 16
}

/// Call once, before any `Canvas` is made.
pub fn init() {
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    let mut token = 0;
    // SAFETY: valid pointers; no output is needed with the default input.
    unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
}

pub struct Canvas {
    dc: HDC,
    graphics: *mut GpGraphics,
}

// SAFETY (all methods): GDI+ checks its handles and returns an error for a null
// one, so a failed creation only means that a shape is not drawn.
impl Canvas {
    pub fn new(dc: HDC) -> Canvas {
        let mut graphics = null_mut();
        unsafe {
            GdipCreateFromHDC(dc, &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        }
        Canvas { dc, graphics }
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32, color: Color) {
        unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill(argb(color), &mut brush);
            GdipFillEllipse(self.graphics, brush.cast(), cx - r, cy - r, r * 2.0, r * 2.0);
            GdipDeleteBrush(brush.cast());
        }
    }

    pub fn fill_rect(&self, r: &RECT, color: Color) {
        unsafe {
            let brush = CreateSolidBrush(colorref(color));
            FillRect(self.dc, r, brush);
            DeleteObject(brush);
        }
    }

    fn rounded(&self, r: &RECT, radius: f32, draw: impl FnOnce(*mut GpPath)) {
        let (x, y) = (r.left as f32, r.top as f32);
        let (w, h) = ((r.right - r.left) as f32 - 1.0, (r.bottom - r.top) as f32 - 1.0);
        let d = radius * 2.0;
        unsafe {
            let mut path = null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            draw(path);
            GdipDeletePath(path);
        }
    }

    pub fn fill_rounded(&self, r: &RECT, radius: f32, color: Color) {
        self.rounded(r, radius, |path| unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill(argb(color), &mut brush);
            GdipFillPath(self.graphics, brush.cast(), path);
            GdipDeleteBrush(brush.cast());
        });
    }

    fn pen(&self, width: f32, color: Color, draw: impl FnOnce(*mut GpPen)) {
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(argb(color), width, UnitPixel, &mut pen);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
            draw(pen);
            GdipDeletePen(pen);
        }
    }

    pub fn outline_rounded(&self, r: &RECT, radius: f32, width: f32, color: Color) {
        self.pen(width, color, |pen| {
            self.rounded(r, radius, |path| unsafe {
                GdipDrawPath(self.graphics, pen, path);
            })
        });
    }

    /// Part of a circle; angles in degrees, clockwise from the right.
    pub fn arc(&self, center: (f32, f32), r: f32, angles: (f32, f32), width: f32, color: Color) {
        let (x, y) = (center.0 - r, center.1 - r);
        self.pen(width, color, |pen| unsafe {
            GdipDrawArc(self.graphics, pen, x, y, r * 2.0, r * 2.0, angles.0, angles.1);
        });
    }

    pub fn line(&self, from: (f32, f32), to: (f32, f32), width: f32, color: Color) {
        self.pen(width, color, |pen| unsafe {
            GdipDrawLine(self.graphics, pen, from.0, from.1, to.0, to.1);
        });
    }

    /// A smooth S-shaped connection between two points.
    pub fn curve(&self, from: (f32, f32), to: (f32, f32), width: f32, color: Color) {
        let middle = (from.0 + to.0) / 2.0;
        self.pen(width, color, |pen| unsafe {
            GdipDrawBezier(self.graphics, pen, from.0, from.1, middle, from.1, middle, to.1, to.0, to.1);
        });
    }

    pub fn text(&self, text: &str, r: &RECT, font: HFONT, color: Color, format: DRAW_TEXT_FORMAT) {
        let chars: Vec<u16> = text.encode_utf16().collect();
        let mut r = *r;
        unsafe {
            SetBkMode(self.dc, TRANSPARENT as i32);
            SetTextColor(self.dc, colorref(color));
            let old = SelectObject(self.dc, font);
            DrawTextW(
                self.dc,
                if chars.is_empty() { null() } else { chars.as_ptr() },
                chars.len() as i32,
                &mut r,
                format,
            );
            SelectObject(self.dc, old);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.graphics) };
    }
}
