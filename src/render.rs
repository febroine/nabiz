//! Drawing: Direct2D + DirectWrite into a 32-bit transparent DIB, shown with UpdateLayeredWindow.
//! All sizes are in 96-DPI device-independent pixels (DIPs); Direct2D does the scaling.

use std::cell::RefCell;
use std::collections::VecDeque;

use windows::core::{Result, HSTRING};

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use crate::i18n::t;
use crate::config::{Config, Style};
use crate::fmt;
use crate::sensors::cputemp::State as TempState;
use crate::sensors::{History, Snapshot};

pub type Rgba = [f32; 4];

const fn hex(c: u32, a: f32) -> Rgba {
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, a]
}

pub struct Theme {
    pub fg: Rgba,
    pub fg2: Rgba,
    pub muted: Rgba,
    pub cpu: Rgba,
    pub gpu: Rgba,
    pub ram: Rgba,
    pub ssd: Rgba,
    pub down: Rgba,
    pub up: Rgba,
    pub warn: Rgba,
    pub crit: Rgba,
    pub track: Rgba,
    pub pill: Rgba,
    pub sep: Rgba,
    pub card_bg: Rgba,
    pub card_edge: Rgba,
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            fg: hex(0xF3F3F3, 1.0),
            fg2: hex(0xCFCFCF, 1.0),
            muted: hex(0xA9A9A9, 1.0),
            cpu: hex(0x60B8FF, 1.0),
            gpu: hex(0x6CCB5F, 1.0),
            ram: hex(0xB9A2FF, 1.0),
            ssd: hex(0x4FD1C5, 1.0),
            down: hex(0x60B8FF, 1.0),
            up: hex(0xFFA24C, 1.0),
            warn: hex(0xFFA24C, 1.0),
            crit: hex(0xFF6B6B, 1.0),
            track: hex(0xFFFFFF, 0.14),
            pill: hex(0xFFFFFF, 0.07),
            sep: hex(0xFFFFFF, 0.16),
            card_bg: hex(0x262626, 0.98),
            card_edge: hex(0x3A3A3A, 1.0),
        }
    }

    pub fn light() -> Self {
        Self {
            fg: hex(0x1A1A1A, 1.0),
            fg2: hex(0x3D3D3D, 1.0),
            muted: hex(0x5C5C5C, 1.0),
            cpu: hex(0x0067C0, 1.0),
            gpu: hex(0x2F8A26, 1.0),
            ram: hex(0x6A4BC4, 1.0),
            ssd: hex(0x00817A, 1.0),
            down: hex(0x0067C0, 1.0),
            up: hex(0xC25E00, 1.0),
            warn: hex(0xC25E00, 1.0),
            crit: hex(0xC42B1C, 1.0),
            track: hex(0x000000, 0.12),
            pill: hex(0x000000, 0.06),
            sep: hex(0x000000, 0.16),
            card_bg: hex(0xF9F9F9, 0.98),
            card_edge: hex(0xDDDDDD, 1.0),
        }
    }

    /// For CPU and GPU: orange at 80°, red at 90°.
    fn temp_color(&self, t: Option<f32>) -> Option<Rgba> {
        self.temp_color_at(t, 80.0, 90.0)
    }

    fn temp_color_at(&self, t: Option<f32>, warn: f32, crit: f32) -> Option<Rgba> {
        match t {
            Some(t) if t >= crit => Some(self.crit),
            Some(t) if t >= warn => Some(self.warn),
            _ => None,
        }
    }
}

fn color(c: Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3] }
}

fn v2(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

// ───────────────────────── Surface (pixel buffer of the layered window) ─────────────────────────

pub struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new() -> Self {
        let dc = unsafe { CreateCompatibleDC(None) };
        Self { dc, bmp: HBITMAP::default(), old: HGDIOBJ::default(), w: 0, h: 0 }
    }

    fn ensure(&mut self, w: i32, h: i32) -> bool {
        if w == self.w && h == self.h && !self.bmp.is_invalid() {
            return true;
        }
        unsafe {
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(self.dc, &bi, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0) else {
                return false;
            };
            let prev = SelectObject(self.dc, bmp);
            if self.bmp.is_invalid() {
                self.old = prev;
            } else {
                let _ = DeleteObject(self.bmp);
            }
            self.bmp = bmp;
        }
        self.w = w;
        self.h = h;
        true
    }

    /// Frees the pixel buffer (e.g. when the card is hidden); the next paint recreates it.
    pub fn release(&mut self) {
        if self.bmp.is_invalid() {
            return;
        }
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp);
        }
        self.bmp = HBITMAP::default();
        self.w = 0;
        self.h = 0;
    }

    /// Pushes the buffer to the window. If `pos` is given the window moves there (screen coordinates).
    pub fn present(&self, hwnd: HWND, pos: Option<POINT>) {
        unsafe {
            let size = SIZE { cx: self.w, cy: self.h };
            let src = POINT::default();
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                pos.as_ref().map(|p| p as *const POINT),
                Some(&size),
                self.dc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.bmp.is_invalid() {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bmp);
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

// ───────────────────────── Painter ─────────────────────────

pub struct Renderer {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    formats: RefCell<Vec<((u32, i32, u32), IDWriteTextFormat)>>,
}

const SEMI: DWRITE_FONT_WEIGHT = DWRITE_FONT_WEIGHT_SEMI_BOLD;
const REG: DWRITE_FONT_WEIGHT = DWRITE_FONT_WEIGHT_NORMAL;

impl Renderer {
    pub fn new() -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (rt, brush) = Self::target(&d2d)?;
            Ok(Self { d2d, dw, rt, brush, formats: RefCell::new(Vec::new()) })
        }
    }

    unsafe fn target(d2d: &ID2D1Factory) -> Result<(ID2D1DCRenderTarget, ID2D1SolidColorBrush)> {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            // Software rendering: not worth loading the GPU driver (hundreds of MB) for 270×48 pixels.
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt = d2d.CreateDCRenderTarget(&props)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        let brush = rt.CreateSolidColorBrush(&color([1.0; 4]), None)?;
        Ok((rt, brush))
    }

    /// `f` runs once dry to measure (returns the size), then draws at the real size.
    pub fn paint<F>(&mut self, surf: &mut Surface, scale: f32, height: Option<f32>, f: F) -> (f32, f32)
    where
        F: Fn(&Painter) -> (f32, f32),
    {
        let (w, h) = f(&Painter { r: self, dry: true });
        let h = height.unwrap_or(h);
        let pw = (w * scale).ceil().max(1.0) as i32;
        let ph = (h * scale).ceil().max(1.0) as i32;
        if !surf.ensure(pw, ph) {
            return (w, h);
        }
        unsafe {
            let rc = RECT { left: 0, top: 0, right: pw, bottom: ph };
            if self.rt.BindDC(surf.dc, &rc).is_err() {
                return (w, h);
            }
            self.rt.SetDpi(96.0 * scale, 96.0 * scale);
            self.rt.BeginDraw();
            // Fully transparent pixels get no mouse input; leave an almost invisible background.
            self.rt.Clear(Some(&color([0.0, 0.0, 0.0, 1.0 / 255.0])));
            f(&Painter { r: self, dry: false });
            if self.rt.EndDraw(None, None).is_err() {
                // If the graphics device was reset, rebuild the target; the next tick will be fine.
                if let Ok((rt, brush)) = Self::target(&self.d2d) {
                    self.rt = rt;
                    self.brush = brush;
                }
            }
        }
        (w, h)
    }

    fn format(&self, size: f32, weight: DWRITE_FONT_WEIGHT, line: f32) -> Option<IDWriteTextFormat> {
        // The locale is part of the format, so a language switch must not reuse the old one.
        let key = ((size * 10.0) as u32 | (crate::i18n::is_en() as u32) << 31, weight.0, (line * 10.0) as u32);
        if let Some((_, f)) = self.formats.borrow().iter().find(|(k, _)| *k == key) {
            return Some(f.clone());
        }
        let f = unsafe {
            let f = self
                .dw
                .CreateTextFormat(
                    &HSTRING::from("Segoe UI Variable Text"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    &HSTRING::from(crate::i18n::locale()),
                )
                .ok()?;
            // Center the line: put the cap/digit height (~0.72 em) in the middle of the line box.
            let _ = f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.5 + size * 0.36);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };
        self.formats.borrow_mut().push((key, f.clone()));
        Some(f)
    }
}

pub struct Painter<'a> {
    r: &'a Renderer,
    dry: bool,
}

impl Painter<'_> {
    fn layout(&self, s: &str, size: f32, weight: DWRITE_FONT_WEIGHT, line: f32) -> Option<windows::Win32::Graphics::DirectWrite::IDWriteTextLayout> {
        let f = self.r.format(size, weight, line)?;
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe { self.r.dw.CreateTextLayout(&wide, &f, 4096.0, line).ok() }
    }

    pub fn measure(&self, s: &str, size: f32, weight: DWRITE_FONT_WEIGHT) -> f32 {
        let Some(l) = self.layout(s, size, weight, size * 1.5) else { return 0.0 };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.GetMetrics(&mut m);
        }
        m.widthIncludingTrailingWhitespace
    }

    /// (x, y) is the top-left of the line box; text is centered vertically in it. Returns the width.
    pub fn text(&self, s: &str, x: f32, y: f32, size: f32, weight: DWRITE_FONT_WEIGHT, line: f32, c: Rgba) -> f32 {
        let Some(l) = self.layout(s, size, weight, line) else { return 0.0 };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.GetMetrics(&mut m);
            if !self.dry {
                self.r.brush.SetColor(&color(c));
                self.r.rt.DrawTextLayout(v2(x, y), &l, &self.r.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
        }
        m.widthIncludingTrailingWhitespace
    }

    /// Puts text of different sizes on the same baseline.
    pub fn text_on(&self, s: &str, x: f32, baseline: f32, size: f32, weight: DWRITE_FONT_WEIGHT, c: Rgba) -> f32 {
        let line = size * 1.5;
        self.text(s, x, baseline - (line * 0.5 + size * 0.36), size, weight, line, c)
    }

    pub fn rrect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
        if self.dry || w <= 0.0 || h <= 0.0 {
            return;
        }
        unsafe {
            self.r.brush.SetColor(&color(c));
            let rr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r };
            self.r.rt.FillRoundedRectangle(&rr, &self.r.brush);
        }
    }

    pub fn rrect_stroke(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba, width: f32) {
        if self.dry {
            return;
        }
        unsafe {
            self.r.brush.SetColor(&color(c));
            let rr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r };
            self.r.rt.DrawRoundedRectangle(&rr, &self.r.brush, width, None);
        }
    }

    /// Line graph of recent values; `fill` shades the area below. Values are right-aligned (newest at the right).
    pub fn spark(&self, vals: &VecDeque<f32>, max: f32, x: f32, y: f32, w: f32, h: f32, c: Rgba, fill: bool) {
        if self.dry || vals.len() < 2 || max <= 0.0 {
            return;
        }
        let n = crate::sensors::HISTORY;
        let step = w / (n - 1) as f32;
        let x0 = x + w - step * (vals.len() - 1) as f32;
        let pt = |i: usize, v: f32| v2(x0 + step * i as f32, y + h - (v / max).clamp(0.0, 1.0) * h);
        // Until the history is full, extend the oldest value to the left edge so a short history
        // doesn't draw a box with a vertical edge in the middle of the graph.
        let left = v2(x, y + h - (vals[0] / max).clamp(0.0, 1.0) * h);
        unsafe {
            let Ok(geo) = self.r.d2d.CreatePathGeometry() else { return };
            let Ok(sink) = geo.Open() else { return };
            if fill {
                sink.BeginFigure(v2(x, y + h), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(left);
                for (i, v) in vals.iter().enumerate() {
                    sink.AddLine(pt(i, *v));
                }
                sink.AddLine(v2(x + w, y + h));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            sink.BeginFigure(left, D2D1_FIGURE_BEGIN_HOLLOW);
            for (i, v) in vals.iter().enumerate() {
                sink.AddLine(pt(i, *v));
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_err() {
                return;
            }
            if fill {
                self.r.brush.SetColor(&color([c[0], c[1], c[2], 0.22]));
                self.r.rt.FillGeometry(&geo, &self.r.brush, None);
            }
            self.r.brush.SetColor(&color(c));
            self.r.rt.DrawGeometry(&geo, &self.r.brush, 1.2, None);
        }
    }
}

// ───────────────────────── Taskbar strip ─────────────────────────

pub struct Metric<'a> {
    pub label: &'static str,
    pub val: Option<f32>,
    /// Whether to show the temperature slot (just the label if there's no sensor).
    pub temp_slot: bool,
    pub temp: Option<f32>,
    pub accent: Rgba,
    pub hist: &'a VecDeque<f32>,
    /// A temperature-only metric (SSD): the main value is the temperature, the bar is scaled 0–85°.
    pub temp_only: bool,
    /// (orange, red) thresholds
    pub limits: (f32, f32),
}

impl Metric<'_> {
    fn hot(&self, th: &Theme) -> Option<Rgba> {
        th.temp_color_at(self.temp, self.limits.0, self.limits.1)
    }
    /// Fill level 0–1 for the bar and graph.
    fn fill(&self) -> f32 {
        if self.temp_only {
            self.temp.unwrap_or(0.0) / TEMP_SCALE
        } else {
            self.val.unwrap_or(0.0) / 100.0
        }
    }
    fn main_text(&self) -> String {
        if self.temp_only {
            fmt::temp(self.temp)
        } else {
            fmt::pct(self.val)
        }
    }
    fn main_ref(&self) -> &'static str {
        if self.temp_only {
            "100°"
        } else {
            crate::i18n::t("%100", "100%")
        }
    }
}

/// Top of the temperature scale for the SSD bar and graph.
const TEMP_SCALE: f32 = 85.0;

pub struct BarData<'a> {
    pub metrics: Vec<Metric<'a>>,
    pub net: Option<(String, String, &'a VecDeque<f32>, &'a VecDeque<f32>)>,
}

const NET_REF: &str = "↓ 999,9 MB/s";

/// Draws the strip, returns (width, height). `h` is the taskbar height (DIP).
pub fn draw_bar(p: &Painter, style: Style, d: &BarData, th: &Theme, h: f32) -> (f32, f32) {
    let w = match style {
        Style::TwoRow => bar_two_row(p, d, th, h),
        Style::Plain => bar_plain(p, d, th, h),
        Style::Graphs => bar_graphs(p, d, th, h),
    };
    (w, h)
}

fn label_with_temp(m: &Metric, sep: &str) -> (String, String) {
    if m.temp_slot && !m.temp_only {
        (format!("{}{}{}", m.label, sep, fmt::temp(m.temp)), format!("{}{}100°", m.label, sep))
    } else {
        (m.label.to_string(), m.label.to_string())
    }
}

fn bar_two_row(p: &Painter, d: &BarData, th: &Theme, h: f32) -> f32 {
    let mut x = 6.0;
    let top = ((h - 32.0) / 2.0).max(0.0);
    for m in &d.metrics {
        let hot = m.hot(th);
        let bh = (h * 0.58).min(28.0);
        let by = (h - bh) / 2.0;
        p.rrect(x, by, 4.0, bh, 2.0, th.track);
        let f = m.fill().clamp(0.0, 1.0);
        if f > 0.0 {
            let fh = (bh * f).max(2.0);
            p.rrect(x, by + bh - fh, 4.0, fh, 2.0, hot.unwrap_or(m.accent));
        }
        x += 4.0 + 7.0;
        let (label, label_ref) = label_with_temp(m, " ");
        let wv = p.measure(m.main_ref(), 13.0, SEMI).max(p.measure(&label_ref, 11.0, SEMI));
        // For the SSD the temperature is the main value, so that row carries the color.
        let (main_c, label_c) = if m.temp_only { (hot.unwrap_or(th.fg), th.muted) } else { (th.fg, hot.unwrap_or(th.muted)) };
        p.text(&m.main_text(), x, top, 13.0, SEMI, 16.0, main_c);
        let lw = if hot.is_some() && !m.temp_only { SEMI } else { REG };
        p.text(&label, x, top + 16.0, 11.0, lw, 16.0, label_c);
        x += wv + 16.0;
    }
    if let Some((down, up, _, _)) = &d.net {
        let aw = p.measure("↓ ", 12.0, REG);
        p.text("↓", x, top, 12.0, REG, 16.0, th.down);
        p.text(down, x + aw, top, 12.0, REG, 16.0, th.fg);
        p.text("↑", x, top + 16.0, 12.0, REG, 16.0, th.up);
        p.text(up, x + aw, top + 16.0, 12.0, REG, 16.0, th.fg2);
        x += p.measure(NET_REF, 12.0, REG) + 6.0;
    } else {
        x -= 10.0;
    }
    x
}

fn bar_plain(p: &Painter, d: &BarData, th: &Theme, h: f32) -> f32 {
    let mut x = 6.0;
    let base = h / 2.0 + 4.7;
    for m in &d.metrics {
        let hot = m.hot(th);
        x += p.text_on(m.label, x, base, 10.0, SEMI, th.muted) + 5.0;
        let main_c = if m.temp_only { hot.unwrap_or(th.fg) } else { th.fg };
        p.text_on(&m.main_text(), x, base, 13.0, SEMI, main_c);
        x += p.measure(m.main_ref(), 13.0, SEMI);
        if m.temp_slot && !m.temp_only {
            x += 4.0;
            p.text_on(&fmt::temp(m.temp), x, base, 13.0, if hot.is_some() { SEMI } else { REG }, hot.unwrap_or(th.fg2));
            x += p.measure("100°", 13.0, REG);
        }
        x += 12.0;
    }
    if let Some((down, up, _, _)) = &d.net {
        if !d.metrics.is_empty() {
            p.rrect(x, (h - 20.0) / 2.0, 1.0, 20.0, 0.0, th.sep);
            x += 1.0 + 12.0;
        }
        let top = (h - 30.0) / 2.0;
        let aw = p.measure("↓ ", 11.0, REG);
        p.text("↓", x, top, 11.0, REG, 15.0, th.down);
        p.text(down, x + aw, top, 11.0, REG, 15.0, th.fg);
        p.text("↑", x, top + 15.0, 11.0, REG, 15.0, th.up);
        p.text(up, x + aw, top + 15.0, 11.0, REG, 15.0, th.fg2);
        x += p.measure(NET_REF, 11.0, REG) + 6.0;
    } else {
        x -= 6.0;
    }
    x
}

fn bar_graphs(p: &Painter, d: &BarData, th: &Theme, h: f32) -> f32 {
    let mut x = 4.0;
    let ph = (h - 10.0).clamp(24.0, 36.0);
    let top = (h - ph) / 2.0;
    for m in &d.metrics {
        let hot = m.hot(th);
        let (label, label_ref) = label_with_temp(m, " · ");
        let pw = (p.measure(&label_ref, 9.0, SEMI).max(p.measure(m.main_ref(), 14.0, SEMI)) + 14.0).max(60.0);
        p.rrect(x, top, pw, ph, 6.0, th.pill);
        let max = if m.temp_only { TEMP_SCALE } else { 100.0 };
        p.spark(m.hist, max, x + 1.0, top + ph * 0.35, pw - 2.0, ph * 0.65 - 1.0, m.accent, true);
        if let Some(c) = hot {
            p.rrect_stroke(x + 0.75, top + 0.75, pw - 1.5, ph - 1.5, 5.5, c, 1.5);
        }
        p.text(&label, x + 7.0, top + 2.0, 9.0, SEMI, 12.0, hot.unwrap_or(th.muted));
        p.text(&m.main_text(), x + 7.0, top + 13.0, 14.0, SEMI, 18.0, th.fg);
        x += pw + 6.0;
    }
    if let Some((down, up, hd, hu)) = &d.net {
        let pw = p.measure(NET_REF, 11.0, REG) + 14.0;
        p.rrect(x, top, pw, ph, 6.0, th.pill);
        let max = hd.iter().chain(hu.iter()).cloned().fold(50.0 * 1024.0, f32::max);
        let gy = top + ph * 0.3;
        let gh = ph * 0.7 - 2.0;
        p.spark(hd, max, x + 1.0, gy, pw - 2.0, gh, [th.down[0], th.down[1], th.down[2], 0.85], false);
        p.spark(hu, max, x + 1.0, gy, pw - 2.0, gh, [th.up[0], th.up[1], th.up[2], 0.85], false);
        let ty = top + (ph - 30.0) / 2.0;
        let aw = p.measure("↓ ", 11.0, REG);
        p.text("↓", x + 7.0, ty, 11.0, REG, 15.0, th.down);
        p.text(down, x + 7.0 + aw, ty, 11.0, REG, 15.0, th.fg);
        p.text("↑", x + 7.0, ty + 15.0, 11.0, REG, 15.0, th.up);
        p.text(up, x + 7.0 + aw, ty + 15.0, 11.0, REG, 15.0, th.fg2);
        x += pw + 4.0;
    } else {
        x -= 2.0;
    }
    x
}

// ───────────────────────── Hover card ─────────────────────────

pub struct CardData<'a> {
    pub snap: &'a Snapshot,
    pub hist: &'a History,
    pub cfg: &'a Config,
    pub cpu_name: &'a str,
    pub gpu_name: &'a str,
    pub gpu_present: bool,
    pub temp_state: TempState,
    pub ssd_model: &'a str,
    pub ssd_present: bool,
    /// Card width (DIP): the same as the strip on the taskbar.
    pub width: f32,
}

/// Narrowest card: a title + model name and the "13,5 / 31,6 GB · 43%" row must fit.
pub const CARD_MIN_W: f32 = 260.0;

pub fn draw_card(p: &Painter, d: &CardData, th: &Theme) -> (f32, f32) {
    // Minimum so the text fits when the strip is very narrow (few metrics selected).
    let w = d.width.max(CARD_MIN_W).round();
    let pad = 16.0;
    let inner = w - pad * 2.0;
    // The background can't be drawn before the height is known, so measure first, then draw.
    let h = card_body(&Painter { r: p.r, dry: true }, d, th, pad, inner);
    if p.dry {
        // Measuring pass: the size is all `paint` needs.
        return (w, h);
    }
    p.rrect(0.5, 0.5, w - 1.0, h - 1.0, 8.0, th.card_bg);
    p.rrect_stroke(0.5, 0.5, w - 1.0, h - 1.0, 8.0, th.card_edge, 1.0);
    card_body(p, d, th, pad, inner);
    (w, h)
}

fn card_body(p: &Painter, d: &CardData, th: &Theme, pad: f32, inner: f32) -> f32 {
    let s = d.snap;
    let mut y = pad - 2.0;
    let title = |y: &mut f32, t: &str, sub: &str| {
        p.text(t, pad, *y, 14.0, SEMI, 22.0, th.fg);
        // The subtitle doesn't affect the height, so the measuring pass skips it.
        if !sub.is_empty() && !p.dry {
            // Keep the left 90 DIP for the title; a long model name would otherwise
            // run past the right padding and get clipped at the surface edge.
            let avail = inner - 90.0;
            let (fit, sw) = fit_ellipsis(sub, avail, |s| p.measure(s, 11.0, REG));
            p.text(&fit, pad + inner - sw, *y + 1.0, 11.0, REG, 22.0, th.muted);
        }
        *y += 26.0;
    };
    let row = |y: &mut f32, k: &str, v: &str, vc: Rgba| {
        p.text(k, pad, *y, 13.0, REG, 20.0, th.muted);
        let vw = p.measure(v, 13.0, REG);
        p.text(v, pad + inner - vw, *y, 13.0, REG, 20.0, vc);
        *y += 21.0;
    };
    let graph = |y: &mut f32, h: &VecDeque<f32>, c: Rgba| {
        p.rrect(pad, *y + 40.0, inner, 1.0, 0.0, th.sep);
        p.spark(h, 100.0, pad, *y, inner, 40.0, c, true);
        *y += 48.0;
    };
    let temp_row = |y: &mut f32, tv: Option<f32>, note: &str| {
        let txt = match tv {
            Some(v) => format!("{:.0} °C", v),
            None => note.to_string(),
        };
        let c = th.temp_color(tv).unwrap_or(if tv.is_some() { th.fg } else { th.muted });
        row(y, t("Sıcaklık", "Temperature"), &txt, c);
    };

    title(&mut y, t("İşlemci", "Processor"), &short_cpu(d.cpu_name));
    graph(&mut y, &d.hist.cpu, th.cpu);
    row(&mut y, t("Kullanım", "Usage"), &fmt::pct(s.cpu), th.fg);
    let note = match d.temp_state {
        TempState::Ok => t("okunamadı", "unavailable"),
        TempState::NoAdmin => t("yönetici izni gerekli", "needs admin"),
        TempState::NoDriver => t("sürücü kurulu değil", "driver not installed"),
        TempState::Unsupported => t("desteklenmiyor", "not supported"),
        TempState::Failed => t("okunamadı", "unavailable"),
    };
    // Turned off by the user (working sensor or not): say so rather than "unavailable".
    let note = if d.cfg.cpu_temp { note } else { t("kapalı (sağ tık)", "off (right-click)") };
    temp_row(&mut y, s.cpu_temp, note);
    y += 8.0;

    if d.gpu_present {
        title(&mut y, t("Ekran kartı", "Graphics card"), d.gpu_name.trim_start_matches("NVIDIA ").trim_start_matches("AMD "));
        graph(&mut y, &d.hist.gpu, th.gpu);
        row(&mut y, t("Kullanım", "Usage"), &fmt::pct(s.gpu), th.fg);
        if s.gpu_temp.is_some() {
            temp_row(&mut y, s.gpu_temp, "");
        }
        if let Some((used, total)) = s.vram {
            row(&mut y, t("Video belleği", "Video memory"), &format!("{} / {} GB", fmt::gb(used), fmt::gb(total)), th.fg);
        }
        y += 8.0;
    }

    if d.ssd_present {
        title(&mut y, t("Depolama", "Storage"), d.ssd_model);
        let st = s.ssd_temp;
        let txt = st.map(|v| format!("{:.0} °C", v)).unwrap_or_else(|| t("okunamadı", "unavailable").into());
        let c = th.temp_color_at(st, 65.0, 75.0).unwrap_or(if st.is_some() { th.fg } else { th.muted });
        row(&mut y, t("Sıcaklık", "Temperature"), &txt, c);
        y += 8.0;
    }

    title(&mut y, t("Bellek", "Memory"), "");
    row(&mut y, t("Kullanım", "Usage"), &format!("{} / {} GB · {}", fmt::gb(s.ram_used), fmt::gb(s.ram_total), fmt::pct(s.ram_pct)), th.fg);
    y += 8.0;

    title(&mut y, t("Ağ", "Network"), "");
    let max = d.hist.down.iter().chain(d.hist.up.iter()).cloned().fold(50.0 * 1024.0, f32::max);
    p.rrect(pad, y + 40.0, inner, 1.0, 0.0, th.sep);
    p.spark(&d.hist.down, max, pad, y, inner, 40.0, th.down, false);
    p.spark(&d.hist.up, max, pad, y, inner, 40.0, th.up, false);
    y += 48.0;
    row(&mut y, t("↓ İndirme", "↓ Download"), &fmt::rate(s.down), th.fg);
    row(&mut y, t("↑ Yükleme", "↑ Upload"), &fmt::rate(s.up), th.fg);
    y += 6.0;
    p.text(t("Sol tık: Görev Yöneticisi · Sağ tık: ayarlar", "Left-click: Task Manager · Right-click: settings"), pad, y, 11.0, REG, 16.0, th.muted);
    y += 16.0 + pad - 2.0;
    y
}

/// "AMD Ryzen 7 7800X3D 8-Core Processor" → "Ryzen 7 7800X3D"
fn short_cpu(s: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for w in s.split_whitespace() {
        if w.ends_with("-Core") || w == "Processor" || w == "CPU" || w == "@" || w.contains("(R)") || w.contains("(TM)") {
            if w == "@" {
                break;
            }
            continue;
        }
        if w == "AMD" || w == "Intel" {
            continue;
        }
        out.push(w);
    }
    out.join(" ")
}

/// Shortens `s` with a trailing "…" so it is at most `avail` wide; returns the text and its width.
/// Binary search on the char count keeps it to ~log2(len) layouts, since the card redraws every tick.
fn fit_ellipsis(s: &str, avail: f32, measure: impl Fn(&str) -> f32) -> (std::borrow::Cow<'_, str>, f32) {
    let full = measure(s);
    if full <= avail || s.is_empty() {
        return (s.into(), full);
    }
    // Byte offsets of char boundaries, so slicing never splits a UTF-8 char.
    let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
    let cut = |n: usize| format!("{}…", s[..ends[n]].trim_end());
    // Largest n (chars kept) whose "prefix…" fits; n = 0 ("…" alone) is the floor.
    let (mut lo, mut hi) = (0usize, ends.len() - 1);
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if measure(&cut(mid)) <= avail {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let out = cut(lo);
    let w = measure(&out);
    (out.into(), w)
}

#[cfg(test)]
mod tests {
    #[test]
    fn cpu_names() {
        assert_eq!(super::short_cpu("AMD Ryzen 7 7800X3D 8-Core Processor"), "Ryzen 7 7800X3D");
        assert_eq!(super::short_cpu("13th Gen Intel(R) Core(TM) i7-13700K"), "13th Gen i7-13700K");
    }

    #[test]
    fn ellipsis_fits() {
        // Fake font: every char is 1 unit wide.
        let m = |s: &str| s.chars().count() as f32;
        let (t, w) = super::fit_ellipsis("GeForce RTX 4070", 20.0, m);
        assert_eq!((t.as_ref(), w), ("GeForce RTX 4070", 16.0));
        let (t, w) = super::fit_ellipsis("Samsung SSD 990 PRO", 9.0, m);
        assert_eq!(t, "Samsung…"); // "Samsung " trimmed before the ellipsis
        assert!(w <= 9.0);
        let (t, _) = super::fit_ellipsis("ğüşİöç ABC", 4.0, m);
        assert_eq!(t, "ğüş…");
        let (t, _) = super::fit_ellipsis("abc", 0.5, m);
        assert_eq!(t, "…");
    }
}
