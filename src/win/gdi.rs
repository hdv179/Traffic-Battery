//! Vẽ chữ bằng GDI vào DIB 32-bit rồi chuyển độ phủ thành kênh alpha,
//! dùng cho UpdateLayeredWindow (widget) và CreateIconIndirect (icon khay).

use super::util::wide;
use crate::layout::Seg;
use crate::runcat;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

pub struct Canvas {
    pub hdc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Option<Canvas> {
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(hdc);
                return None;
            };
            if bits.is_null() {
                let _ = DeleteObject(bmp);
                let _ = DeleteDC(hdc);
                return None;
            }
            let old = SelectObject(hdc, bmp);
            Some(Canvas { hdc, bmp, old, bits: bits as *mut u32, w, h })
        }
    }

    pub fn px(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) }
    }

    /// Chuyển bitmap thành icon 32-bit (alpha thẳng, không premultiplied).
    pub fn into_icon(mut self) -> Option<HICON> {
        unsafe {
            SelectObject(self.hdc, self.old);
            self.old = HGDIOBJ::default();
            let mask = CreateBitmap(self.w, self.h, 1, 1, None);
            let info = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: self.bmp };
            let icon = CreateIconIndirect(&info).ok();
            let _ = DeleteObject(mask);
            icon
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() {
                SelectObject(self.hdc, self.old);
            }
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.hdc);
        }
    }
}

struct Fonts {
    normal: HFONT,
    symbol: HFONT,
}

impl Fonts {
    fn new(px: i32, face: &str) -> Fonts {
        let mk = |face: &str| unsafe {
            let f = wide(face);
            CreateFontW(
                -px,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                ANTIALIASED_QUALITY.0 as u32, // xám, không ClearType: cần để lấy alpha sạch
                DEFAULT_PITCH.0 as u32,
                PCWSTR(f.as_ptr()),
            )
        };
        Fonts { normal: mk(face), symbol: mk("Segoe UI Symbol") }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.normal);
            let _ = DeleteObject(self.symbol);
        }
    }
}

fn seg_width(hdc: HDC, fonts: &Fonts, s: &Seg) -> (i32, i32) {
    unsafe {
        let old = SelectObject(hdc, if s.symbol { fonts.symbol } else { fonts.normal });
        let w16: Vec<u16> = s.text.encode_utf16().collect();
        let mut sz = SIZE::default();
        let _ = GetTextExtentPoint32W(hdc, &w16, &mut sz);
        SelectObject(hdc, old);
        (sz.cx, sz.cy)
    }
}

#[derive(Clone, Copy)]
pub struct Bg {
    pub color: u32,
    pub alpha: u8,
    pub border: Option<u32>,
    pub radius: i32,
}

#[derive(Clone, Copy)]
pub enum RunnerSource<'a> {
    Builtin(&'a [&'a str; 16]),
    Custom(&'a runcat::CustomFrame),
}

#[derive(Clone, Copy)]
pub struct RunnerFrame<'a> {
    pub source: RunnerSource<'a>,
    pub frame_idx: usize,
    pub color: u32,
}

pub struct Layout<'a> {
    pub items: &'a [Vec<Seg>],
    /// Thanh trạng thái 0..1 cho từng mục (song song với `items`).
    pub bars: &'a [Option<f32>],
    pub bar_color: u32,
    /// 1 hoặc 2 hàng.
    pub rows: u8,
    pub font_name: &'a str,
    pub font_px: i32,
    pub height: i32,
    pub pad_x: i32,
    pub gap: i32,
    pub bg: Option<Bg>,
    /// Chiều rộng tối thiểu từng cột; chỉ tăng để widget không giật khi số đổi độ dài.
    pub min_widths: &'a mut Vec<i32>,
    /// Alpha thẳng (icon) thay vì premultiplied (UpdateLayeredWindow).
    pub straight_alpha: bool,
    /// Nếu Some(w): canvas rộng cố định w và chữ căn giữa (dùng cho icon khay).
    pub fixed_width: Option<i32>,
    /// RunCat365 animated runner sprite drawn at the left of the widget.
    pub runner: Option<RunnerFrame<'a>>,
}

/// Hoà màu chữ (độ phủ `cov`) lên một điểm premultiplied có sẵn.
fn over_px(dst: u32, color: u32, cov: u32) -> u32 {
    let (cr, cg, cb) = ((color >> 16) & 255, (color >> 8) & 255, color & 255);
    let (da, dr, dg, db) = (dst >> 24, (dst >> 16) & 255, (dst >> 8) & 255, dst & 255);
    let ia = 255 - cov;
    let a = cov + da * ia / 255;
    let r = (cr * cov / 255 + dr * ia / 255).min(255);
    let g = (cg * cov / 255 + dg * ia / 255).min(255);
    let b = (cb * cov / 255 + db * ia / 255).min(255);
    (a << 24) | (r << 16) | (g << 8) | b
}

fn premul(color: u32, a: u32) -> u32 {
    (a << 24)
        | ((((color >> 16) & 255) * a / 255) << 16)
        | ((((color >> 8) & 255) * a / 255) << 8)
        | ((color & 255) * a / 255)
}

/// Signed distance to a rounded box [0..w] x [0..h] with corner radius `r`.
/// Negative = inside, 0 = edge, positive = outside.
fn round_rect_sdf(x: i32, y: i32, w: i32, h: i32, r: i32) -> f32 {
    if r <= 0 {
        return -1.0;
    }
    let rf = r as f32;
    let cx = (x as f32 + 0.5) - w as f32 * 0.5;
    let cy = (y as f32 + 0.5) - h as f32 * 0.5;
    let hx = w as f32 * 0.5 - rf;
    let hy = h as f32 * 0.5 - rf;
    let dx = (cx.abs() - hx).max(0.0);
    let dy = (cy.abs() - hy).max(0.0);
    (dx * dx + dy * dy).sqrt() - rf
}

fn bg_px_at(col: i32, row: i32, w: i32, h: i32, bg: Option<Bg>) -> u32 {
    let Some(b) = bg else { return 0 };
    if b.radius <= 0 && b.border.is_none() {
        return premul(b.color, b.alpha as u32);
    }
    let d = round_rect_sdf(col, row, w, h, b.radius);
    if d > 0.7 {
        return 0;
    }
    let edge_cov = (0.7 - d).clamp(0.0, 1.0);
    let fill_a = (b.alpha as f32 * edge_cov).round() as u32;
    let mut base = premul(b.color, fill_a);
    if let Some(bc) = b.border {
        // Subtle 1px inner border along [-1.1, 0.2]
        if d > -1.2 {
            let b_cov = ((1.2 + d).clamp(0.0, 1.0) * edge_cov * 220.0).round() as u32;
            base = over_px(base, bc, b_cov);
        }
    }
    base
}

fn blend_px_at(cov: u32, color: u32, base: u32, straight: bool) -> u32 {
    let p = over_px(base, color, cov);
    if straight {
        let a = p >> 24;
        if a == 0 {
            return 0;
        }
        let (r, g, b) = ((((p >> 16) & 255) * 255 / a).min(255), (((p >> 8) & 255) * 255 / a).min(255), ((p & 255) * 255 / a).min(255));
        (a << 24) | (r << 16) | (g << 8) | b
    } else {
        p
    }
}

#[cfg(test)]
fn blend_px(cov: u32, color: u32, bg: Option<Bg>, straight: bool) -> u32 {
    let base = bg.map_or(0, |b| premul(b.color, b.alpha as u32));
    blend_px_at(cov, color, base, straight)
}

fn fill_rect(px: &mut [u32], w: i32, h: i32, x: i32, y: i32, rw: i32, rh: i32, argb: u32) {
    for yy in y.max(0)..(y + rh).min(h) {
        for xx in x.max(0)..(x + rw).min(w) {
            px[(yy * w + xx) as usize] = argb;
        }
    }
}

pub fn render(l: Layout) -> Option<Canvas> {
    unsafe {
        let probe = CreateCompatibleDC(None);
        let fonts = Fonts::new(l.font_px, l.font_name);
        let rows = (l.rows.max(1)) as usize;
        let bar_w = (l.font_px / 3).max(3);
        let bar_extra = |i: usize| if l.bars.get(i).copied().flatten().is_some() { bar_w + 4 } else { 0 };

        // Đo từng mục, rồi gom thành cột.
        let mut measured: Vec<i32> = Vec::with_capacity(l.items.len());
        let mut text_h = l.font_px;
        for (i, it) in l.items.iter().enumerate() {
            let mut w = 0;
            for sg in it {
                let (sw, sh) = seg_width(probe, &fonts, sg);
                w += sw;
                text_h = text_h.max(sh);
            }
            measured.push(w + bar_extra(i));
        }
        let _ = DeleteDC(probe);
        let cols = (measured.len() + rows - 1) / rows;
        let mut col_w: Vec<i32> = (0..cols).map(|c| (0..rows).filter_map(|r| measured.get(c * rows + r)).copied().max().unwrap_or(0)).collect();
        if l.min_widths.len() != cols {
            *l.min_widths = vec![0; cols];
        }
        for (cw, mw) in col_w.iter_mut().zip(l.min_widths.iter_mut()) {
            *mw = (*mw).max(*cw);
            *cw = *mw;
        }
        let runner_sz = if l.runner.is_some() { (l.height - 6).clamp(14, 28) } else { 0 };
        let runner_gap = if l.runner.is_some() && !col_w.is_empty() { (l.gap / 2).max(6) } else { 0 };
        let content: i32 = runner_sz + runner_gap + col_w.iter().sum::<i32>() + l.gap * (cols.saturating_sub(1) as i32);
        let total_w = l.fixed_width.unwrap_or(content + 2 * l.pad_x);
        let start_x = match l.fixed_width {
            Some(w) => (w - content) / 2,
            None => l.pad_x,
        };

        let mut cv = Canvas::new(total_w.max(1), l.height)?;
        SetBkMode(cv.hdc, TRANSPARENT);
        SetTextColor(cv.hdc, COLORREF(0x00FF_FFFF));
        let row_h = l.height / rows as i32;
        let mut spans: Vec<(i32, i32, i32, i32, u32)> = Vec::new(); // x0, x1, y0, y1, color
        let mut bar_rects: Vec<(i32, i32, i32, i32, f32)> = Vec::new(); // x, y, w, h, frac
        let mut col_x = start_x + runner_sz + runner_gap;
        for c in 0..cols {
            for r in 0..rows {
                let idx = c * rows + r;
                let Some(it) = l.items.get(idx) else { continue };
                let y0 = r as i32 * row_h;
                let y = y0 + (row_h - text_h) / 2;
                let mut sx = col_x;
                for sg in it {
                    let (sw, _) = seg_width(cv.hdc, &fonts, sg);
                    let old = SelectObject(cv.hdc, if sg.symbol { fonts.symbol } else { fonts.normal });
                    let w16: Vec<u16> = sg.text.encode_utf16().collect();
                    let _ = TextOutW(cv.hdc, sx, y, &w16);
                    SelectObject(cv.hdc, old);
                    spans.push((sx, sx + sw, y0, y0 + row_h, sg.color));
                    sx += sw;
                }
                if let Some(Some(f)) = l.bars.get(idx) {
                    let bh = (row_h - 4).max(4);
                    bar_rects.push((col_x + col_w[c] - bar_w, y0 + (row_h - bh) / 2, bar_w, bh, *f));
                }
            }
            col_x += col_w[c] + l.gap;
        }
        let _ = GdiFlush();

        let (w, h) = (cv.w, cv.h);
        let (bg, straight) = (l.bg, l.straight_alpha);
        let px = cv.px();
        for row in 0..h {
            for col in 0..w {
                let i = (row * w + col) as usize;
                let cov = (px[i] >> 8) & 0xFF; // kênh G của chữ trắng = độ phủ
                let color = spans
                    .iter()
                    .find(|(a, b, y0, y1, _)| col >= *a && col < *b && row >= *y0 && row < *y1)
                    .map(|sp| sp.4)
                    .unwrap_or(0xFFFFFF);
                let base = bg_px_at(col, row, w, h, bg);
                px[i] = blend_px_at(cov, color, base, straight);
            }
        }
        // Vẽ RunCat365 runner ở bên trái nếu được bật.
        if let Some(rf) = l.runner {
            let rx = start_x;
            let ry = (h - runner_sz) / 2;
            match rf.source {
                RunnerSource::Builtin(f) => runcat::blit_sprite(px, w, h, rx, ry, runner_sz, f, rf.color, rf.frame_idx, straight),
                RunnerSource::Custom(cf) => runcat::blit_custom_frame(px, w, h, rx, ry, runner_sz, cf, rf.color, rf.frame_idx, straight),
            }
        }
        // Thanh trạng thái hiện đại: nền track mờ + thanh đầy theo mức tải.
        for (x, y, bw, bh, f) in bar_rects {
            let track = premul(0x808080, 75);
            fill_rect(px, w, h, x, y, bw, bh, track);
            let fc = f.clamp(0.0, 1.0);
            let fh = ((bh as f32) * fc).round() as i32;
            let fill_rgb = if fc >= 0.85 {
                0xFF5A5A
            } else if fc >= 0.65 {
                0xFBBF24
            } else {
                l.bar_color & 0xFFFFFF
            };
            let fill = 0xFF000000 | fill_rgb;
            fill_rect(px, w, h, x, y + bh - fh, bw, fh, fill);
        }
        Some(cv)
    }
}

/// Mục chữ của skin: vị trí tuyệt đối trong canvas.
pub struct SkinText {
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    /// 0 trái, 1 phải, 2 giữa
    pub align: u8,
    pub color: u32,
}

/// Vẽ nền skin (đã phóng về w×h, premultiplied) rồi chữ lên trên.
pub fn render_skin(bg: &[u32], w: i32, h: i32, texts: &[SkinText], font_name: &str, font_px: i32) -> Option<Canvas> {
    unsafe {
        let fonts = Fonts::new(font_px, font_name);
        let mut cv = Canvas::new(w, h)?;
        SetBkMode(cv.hdc, TRANSPARENT);
        SetTextColor(cv.hdc, COLORREF(0x00FF_FFFF));
        let old = SelectObject(cv.hdc, fonts.normal);
        let mut regions: Vec<(i32, i32, i32, i32, u32)> = Vec::new();
        for t in texts {
            let w16: Vec<u16> = t.text.encode_utf16().collect();
            let mut sz = SIZE::default();
            let _ = GetTextExtentPoint32W(cv.hdc, &w16, &mut sz);
            let x = match t.align {
                1 => t.x + t.w - sz.cx,
                2 => t.x + (t.w - sz.cx) / 2,
                _ => t.x,
            };
            let _ = TextOutW(cv.hdc, x, t.y, &w16);
            regions.push((x, x + sz.cx, t.y, t.y + sz.cy, t.color));
        }
        SelectObject(cv.hdc, old);
        let _ = GdiFlush();
        let px = cv.px();
        for row in 0..h {
            for col in 0..w {
                let i = (row * w + col) as usize;
                let cov = (px[i] >> 8) & 0xFF;
                let base = bg.get(i).copied().unwrap_or(0);
                px[i] = if cov == 0 {
                    base
                } else {
                    let color = regions
                        .iter()
                        .find(|(a, b, y0, y1, _)| col >= *a && col < *b && row >= *y0 && row < *y1)
                        .map(|r| r.4)
                        .unwrap_or(0xFFFFFF);
                    over_px(base, color, cov)
                };
            }
        }
        Some(cv)
    }
}

/// Renders a RunCat365 runner frame directly into a tray-sized HICON.
pub fn render_runner_icon(size: i32, source: RunnerSource<'_>, frame_idx: usize, fg: u32) -> Option<HICON> {
    let mut cv = Canvas::new(size, size)?;
    let px = cv.px();
    px.fill(0);
    match source {
        RunnerSource::Builtin(f) => runcat::blit_sprite(px, size, size, 0, 0, size, f, fg, frame_idx, true),
        RunnerSource::Custom(cf) => runcat::blit_custom_frame(px, size, size, 0, 0, size, cf, fg, frame_idx, true),
    }
    cv.into_icon()
}

#[cfg(test)]
mod tests {
    use super::blend_px;

    #[test]
    fn over_keeps_background() {
        // chữ không phủ -> giữ nguyên nền
        assert_eq!(super::over_px(0xFF102030, 0xFFFFFF, 0), 0xFF102030);
        // phủ hoàn toàn -> màu chữ, đục
        assert_eq!(super::over_px(0xFF102030, 0x00FF00, 255), 0xFF00FF00);
    }

    #[test]
    fn premultiplied_and_straight() {
        // phủ 100%, màu đỏ, không nền
        assert_eq!(blend_px(255, 0xFF0000, None, false), 0xFFFF0000);
        // phủ 50%: premultiplied đỏ ~0x7F
        let p = blend_px(128, 0xFF0000, None, false);
        assert_eq!(p >> 24, 128);
        assert_eq!((p >> 16) & 255, 128);
        // alpha thẳng: màu về lại 255
        let s = blend_px(128, 0xFF0000, None, true);
        assert_eq!((s >> 16) & 255, 255);
        // không phủ, không nền: trong suốt
        assert_eq!(blend_px(0, 0xFFFFFF, None, true), 0);
    }
}
