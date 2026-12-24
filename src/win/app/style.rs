//! Bộ vẽ dùng chung cho các cửa sổ kiểu Windows 11 (Options, Lịch sử lưu lượng, menu khay):
//! bảng màu, font, nền Mica/Acrylic, hình chữ nhật bo góc, chữ có alpha và thanh tiêu đề tự vẽ.

use super::super::gdi::{over_px, Canvas};
use super::super::util;
use crate::config::{Backdrop, Theme};
use crate::win::util::wide;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::SystemInformation::{GetVersionExW, OSVERSIONINFOW};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Chiều cao thanh tiêu đề tự vẽ (px logic ở 96 DPI).
pub const TITLE_H: i32 = 40;
/// Bề rộng mỗi nút thu nhỏ / đóng trên thanh tiêu đề.
pub const CAP_BTN_W: i32 = 46;

/// Bảng màu của giao diện (0xRRGGBB).
#[derive(Clone, Copy, Default)]
pub struct Colors {
    pub dark: bool,
    pub glass: bool,
    pub acrylic: bool,
    pub dpi: i32,
    pub bg: u32,
    /// Nền đục của khung nội dung.
    pub pane: u32,
    pub card: u32,
    pub border: u32,
    pub text: u32,
    pub dim: u32,
    pub field: u32,
    pub accent: u32,
    /// Màu biểu đồ lưu lượng (tải xuống / tải lên / đường lưới).
    pub down: u32,
    pub up: u32,
    pub grid: u32,
}

pub fn scale(dpi: i32, v: i32) -> i32 {
    v * dpi.max(96) / 96
}

pub fn colorref(c: u32) -> COLORREF {
    COLORREF(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
}

/// Màu nhấn của Windows (registry lưu dạng ABGR).
pub fn accent_color(dark: bool) -> u32 {
    let c = util::hkcu_dword(r"Software\Microsoft\Windows\DWM", "AccentColor")
        .map(|v| ((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF))
        .unwrap_or(0x0067C0);
    if dark {
        // Làm sáng để nổi trên nền tối.
        let l = |s: u32| {
            let x = (c >> s) & 255;
            (x + (255 - x) * 2 / 5) << s
        };
        l(16) | l(8) | l(0)
    } else {
        c
    }
}

pub fn colors(dark: bool, glass: bool, acrylic: bool, dpi: i32) -> Colors {
    if dark {
        Colors {
            dark,
            glass,
            acrylic: glass && acrylic,
            dpi,
            bg: 0x272727,
            pane: 0x2B2B2B,
            card: 0x323232,
            border: 0x3D3D3D,
            text: 0xF0F0F0,
            dim: 0x8A8A8A,
            field: 0x2D2D2D,
            accent: accent_color(true),
            down: 0x38BDF8,
            up: 0xF59E0B,
            grid: 0x383838,
        }
    } else {
        Colors {
            dark,
            glass,
            acrylic: glass && acrylic,
            dpi,
            bg: 0xF7F7F7,
            pane: 0xFBFBFB,
            card: 0xFFFFFF,
            border: 0xE5E5E5,
            text: 0x282828,
            dim: 0x9A9A9A,
            field: 0xFFFFFF,
            accent: accent_color(false),
            down: 0x0284C7,
            up: 0xD97706,
            grid: 0xE8E8E8,
        }
    }
}

pub fn windows_build() -> u32 {
    let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    unsafe {
        let _ = GetVersionExW(&mut v);
    }
    v.dwBuildNumber
}

pub unsafe fn mk_font(px: i32, weight: i32, face: &str, quality: u32) -> HFONT {
    let f = wide(face);
    CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, quality, DEFAULT_PITCH.0 as u32, PCWSTR(f.as_ptr()))
}

/// Font chữ tự vẽ lên nền trong suốt: không ClearType để lấy mặt nạ alpha sạch.
pub unsafe fn aa_font(dpi: i32, px: i32, weight: i32, face: &str) -> HFONT {
    mk_font(scale(dpi, px), weight, face, ANTIALIASED_QUALITY.0 as u32)
}

/// Đặt chế độ tối, bo góc cửa sổ và vật liệu nền (Mica/Acrylic) cho cửa sổ.
/// `glass_margins` là vùng kéo giãn khung DWM khi vật liệu nền hoạt động (các phần còn lại
/// do ta vẽ đục hoặc để trong suốt). Trả về `true` nếu nền trong suốt thực sự bật.
pub unsafe fn apply_backdrop(hwnd: HWND, dark: bool, backdrop: Backdrop, glass_margins: MARGINS) -> bool {
    let dark_val: i32 = dark as i32;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark_val as *const _ as *const core::ffi::c_void, 4);
    // Góc bo tròn kiểu Windows 11 (bị bỏ qua một cách vô hại trên Windows 10).
    let corner = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as *const core::ffi::c_void, std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32);
    // DWMSBT_NONE = 1, MAINWINDOW (Mica) = 2, TRANSIENTWINDOW (Acrylic) = 3.
    let kind: i32 = match backdrop {
        Backdrop::Mica => 2,
        Backdrop::Acrylic => 3,
        Backdrop::None => 1,
    };
    let set = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind as *const _ as *const core::ffi::c_void, 4).is_ok();
    // Khi bật "Hiện màu nhấn trên thanh tiêu đề", DWM tô màu nhấn đè lên vật liệu nền ở vùng khung
    // kéo giãn (dải xanh sau thanh tiêu đề tự vẽ). DWMWA_COLOR_NONE tắt lớp màu đó.
    let caption: u32 = if kind == 1 { 0xFFFF_FFFF } else { 0xFFFF_FFFE }; // DEFAULT / NONE
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const _ as *const core::ffi::c_void, 4);
    // Chỉ bật nền trong suốt khi Windows thực sự nhận vật liệu nền (Win11 22H2+).
    let glass = set && kind != 1 && windows_build() >= 22621;
    let mg = if glass {
        glass_margins
    } else {
        MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 0 }
    };
    let _ = DwmExtendFrameIntoClientArea(hwnd, &mg);
    glass
}

/// Tô nền cửa sổ: trong suốt cho Acrylic (DWM tự phủ mờ), lớp mờ nhẹ cho Mica, hoặc nền đặc.
pub fn paint_backdrop(cv: &mut Canvas, c: &Colors) {
    if !c.glass {
        cv.px().fill(0xFF00_0000 | c.bg);
        return;
    }
    if c.acrylic {
        cv.px().fill(0);
        return;
    }
    let scrim = if c.dark { 56 } else { 48 };
    let col = if c.dark { 0x000000 } else { 0xFFFFFF };
    cv.px().fill(over_px(0, col, scrim));
}

/// Chép canvas premultiplied vào DC của WM_PAINT (giữ nguyên kênh alpha) để DWM hiện
/// Mica/Acrylic qua các điểm trong suốt. Cửa sổ KHÔNG được là WS_EX_LAYERED: cửa sổ layered
/// không nhận vật liệu nền của DWM.
pub unsafe fn present_canvas(dc: HDC, cv: &Canvas, w: i32, h: i32) {
    let _ = BitBlt(dc, 0, 0, w, h, cv.hdc, 0, 0, SRCCOPY);
}

/// Xử lý WM_NCACTIVATE: luôn báo "đang hoạt động" cho DWM để vật liệu nền không chuyển sang
/// màu đặc khi cửa sổ mất focus (hoặc chưa từng được kích hoạt, như menu con).
/// lParam = -1: không vẽ lại khung mặc định.
pub unsafe fn keep_backdrop_active(hwnd: HWND) -> LRESULT {
    DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(1), LPARAM(-1));
    LRESULT(1)
}

/// Xác định tối/sáng theo lựa chọn giao diện (Auto = theo Windows).
pub fn theme_dark(theme: Theme) -> bool {
    match theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::Auto => !util::system_is_light(true),
    }
}

/// Tô hình chữ nhật bo góc khử răng cưa (alpha 0..255) lên bộ đệm premultiplied.
pub fn fill_round(px: &mut [u32], stride: i32, rc: RECT, radius: i32, color: u32, alpha: u32) {
    let rows = px.len() as i32 / stride;
    let r = radius as f32;
    for y in rc.top.max(0)..rc.bottom.min(rows) {
        for x in rc.left.max(0)..rc.right.min(stride) {
            let cov = if r <= 0.0 {
                1.0
            } else {
                let cx = x as f32 + 0.5;
                let cy = y as f32 + 0.5;
                let dx = (rc.left as f32 + r - cx).max(cx - (rc.right as f32 - r)).max(0.0);
                let dy = (rc.top as f32 + r - cy).max(cy - (rc.bottom as f32 - r)).max(0.0);
                (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
            };
            let i = (y * stride + x) as usize;
            px[i] = over_px(px[i], color, (cov * alpha as f32) as u32);
        }
    }
}

/// Tô hình chữ nhật đặc (cạnh vuông) lên bộ đệm premultiplied.
pub fn fill_solid(px: &mut [u32], stride: i32, rc: RECT, color: u32, alpha: u32) {
    fill_round(px, stride, rc, 0, color, alpha);
}

/// Vẽ chữ bằng GDI vào mặt nạ rồi ghép lên canvas theo kênh alpha (chữ sắc nét trên nền trong suốt).
pub unsafe fn draw_text(cv: &mut Canvas, font: HFONT, s: &str, rc: RECT, flags: DRAW_TEXT_FORMAT, color: u32, alpha: u32) {
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 || alpha == 0 {
        return;
    }
    let Some(mut mask) = Canvas::new(w, h) else { return };
    SetBkMode(mask.hdc, TRANSPARENT);
    SetTextColor(mask.hdc, COLORREF(0x00FF_FFFF));
    let old = SelectObject(mask.hdc, font);
    let mut t: Vec<u16> = s.encode_utf16().collect();
    let mut mr = RECT { left: 0, top: 0, right: w, bottom: h };
    DrawTextW(mask.hdc, &mut t, &mut mr, flags);
    SelectObject(mask.hdc, old);
    let _ = GdiFlush();
    let (cw, ch) = (cv.w, cv.h);
    let src = mask.px();
    let dst = cv.px();
    for y in 0..h {
        let cy = rc.top + y;
        if cy < 0 || cy >= ch {
            continue;
        }
        for x in 0..w {
            let cx = rc.left + x;
            if cx < 0 || cx >= cw {
                continue;
            }
            let cov = (src[(y * w + x) as usize] >> 8) & 0xFF;
            if cov != 0 {
                let a = cov * alpha / 255;
                let i = (cy * cw + cx) as usize;
                dst[i] = over_px(dst[i], color, a);
            }
        }
    }
}

/// Bề rộng chuỗi theo font (px tại DPI hiện tại).
pub unsafe fn text_width(font: HFONT, s: &str) -> i32 {
    let dc = GetDC(None);
    let old = SelectObject(dc, font);
    let mut w16: Vec<u16> = s.encode_utf16().collect();
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(dc, &w16, &mut sz);
    SelectObject(dc, old);
    ReleaseDC(None, dc);
    w16.clear();
    sz.cx
}

/// Thông tin thanh tiêu đề tự vẽ.
pub struct Caption<'a> {
    pub title: &'a str,
    pub active: bool,
    /// Nút đang được rê chuột: 0 = thu nhỏ, 1 = đóng.
    pub hover: Option<u8>,
    pub font: HFONT,
}

/// Vẽ thanh tiêu đề: biểu tượng + tên cửa sổ, hai nút thu nhỏ / đóng ở góc phải.
pub unsafe fn paint_title_bar(cv: &mut Canvas, w: i32, c: &Colors, cap: &Caption) {
    let dpi = c.dpi;
    let th = scale(dpi, TITLE_H);
    let bw = scale(dpi, CAP_BTN_W);
    let tint = if c.dark { 0xFFFFFF } else { 0x000000 };
    let icon_font = aa_font(dpi, 10, 400, "Segoe MDL2 Assets");
    for idx in 0..2u8 {
        let left = w - (2 - idx as i32) * bw;
        let rc = RECT { left, top: 0, right: left + bw, bottom: th };
        let hot = cap.active && cap.hover == Some(idx);
        if hot {
            if idx == 1 {
                fill_round(cv.px(), w, rc, 0, 0xC42B1C, 255);
            } else {
                fill_round(cv.px(), w, rc, 0, tint, if c.dark { 22 } else { 16 });
            }
        }
        let (glyph, fg, ga) = if idx == 0 {
            ("\u{E921}", c.text, if hot || cap.active { 255 } else { 140 })
        } else if hot {
            ("\u{E8BB}", 0xFFFFFF, 255)
        } else {
            ("\u{E8BB}", c.text, if cap.active { 255 } else { 140 })
        };
        draw_text(cv, icon_font, glyph, rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, fg, ga);
    }
    let _ = DeleteObject(icon_font);
    let icon_px = scale(dpi, 20);
    let _ = DrawIconEx(cv.hdc, scale(dpi, 16), (th - icon_px) / 2, super::app_icon(), icon_px, icon_px, 0, HBRUSH::default(), DI_NORMAL);
    let _ = GdiFlush();
    let rc = RECT { left: scale(dpi, 46), top: 0, right: w - 2 * bw - scale(dpi, 8), bottom: th };
    draw_text(cv, cap.font, cap.title, rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS, c.text, if cap.active { 255 } else { 140 });
}

/// Đưa cửa sổ lên trước và lấy focus, kể cả khi tiến trình khác đang giữ foreground.
pub unsafe fn force_foreground(hwnd: HWND) {
    let fg = GetForegroundWindow();
    let fg_tid = GetWindowThreadProcessId(fg, None);
    let cur = GetCurrentThreadId();
    let attach = fg_tid != 0 && fg_tid != cur && fg != hwnd;
    if attach {
        let _ = AttachThreadInput(cur, fg_tid, true);
    }
    let _ = BringWindowToTop(hwnd);
    let _ = SetForegroundWindow(hwnd);
    let _ = SetFocus(hwnd);
    if attach {
        let _ = AttachThreadInput(cur, fg_tid, false);
    }
}
