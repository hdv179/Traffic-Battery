//! Cửa sổ Lịch sử lưu lượng kiểu Windows 11: thanh tiêu đề tự vẽ, nền Mica/Acrylic và khung nội
//! dung bo góc nổi trên vật liệu nền, cùng bảng màu / font với cửa sổ Options.

use super::style::{self, Caption, Colors, CAP_BTN_W, TITLE_H};
use super::{with_app, App};
use crate::config::{Backdrop, Lang};
use crate::fmt;
use crate::i18n::{tr, Key};
use crate::win::gdi::Canvas;
use crate::win::util::wide;
use std::cell::RefCell;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

const HIST_W: i32 = 760;
const HIST_H: i32 = 448;
/// Gốc khung nội dung (dưới thanh tiêu đề).
const BODY_Y: i32 = TITLE_H + 4;

struct HistState {
    hwnd: HWND,
    title: String,
    dpi: i32,
    c: Colors,
    hover: Option<u8>,
    f_caption: HFONT,
    f_head: HFONT,
    f_body: HFONT,
    f_small: HFONT,
    days: Vec<(String, u64, u64)>,
    lang: Lang,
}

thread_local! {
    static HIST: RefCell<Option<HistState>> = const { RefCell::new(None) };
}

struct Snap {
    days: Vec<(String, u64, u64)>,
    dark: bool,
    lang: Lang,
    backdrop: Backdrop,
    title: String,
}

/// Chụp dữ liệu cần thiết từ App (gọi trực tiếp trên `&App`, không mượn lại `APP`).
fn snap_from(app: &App) -> Snap {
    let n = app.history.days.len();
    let days: Vec<(String, u64, u64)> = app.history.days.iter().skip(n.saturating_sub(30)).map(|(k, v)| (k.clone(), v.0, v.1)).collect();
    let lang = app.lang();
    Snap {
        days,
        dark: app.is_dark(false),
        lang,
        backdrop: app.cfg.backdrop,
        title: tr(lang, Key::History).trim_end_matches('…').to_string(),
    }
}

unsafe fn make_fonts(dpi: i32) -> (HFONT, HFONT, HFONT, HFONT) {
    (
        style::aa_font(dpi, 13, 600, "Segoe UI"),
        style::aa_font(dpi, 16, 600, "Segoe UI"),
        style::aa_font(dpi, 13, 400, "Segoe UI"),
        style::aa_font(dpi, 11, 400, "Segoe UI"),
    )
}

/// Cập nhật theme / vật liệu nền. Không giữ mượn `HIST` trong lúc gọi DWM vì các lời gọi đó có
/// thể đồng bộ gửi thông điệp (WM_NCCALCSIZE, WM_SETTINGCHANGE...) ngược vào window proc.
unsafe fn apply_style(hwnd: HWND, dark: bool, backdrop: Backdrop) {
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    // Khung DWM phủ toàn cửa sổ để Mica/Acrylic hiện cả sau khung biểu đồ.
    let mg = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    let glass = style::apply_backdrop(hwnd, dark, backdrop, mg);
    let c = style::colors(dark, glass, backdrop == Backdrop::Acrylic, dpi);
    HIST.with(|h| {
        if let Some(st) = h.borrow_mut().as_mut() {
            if st.dpi != dpi || st.f_caption.is_invalid() {
                for f in [st.f_caption, st.f_head, st.f_body, st.f_small] {
                    if !f.is_invalid() {
                        let _ = DeleteObject(f);
                    }
                }
                let (a, b, c, d) = make_fonts(dpi);
                st.f_caption = a;
                st.f_head = b;
                st.f_body = c;
                st.f_small = d;
            }
            st.dpi = dpi;
            st.c = c;
        }
    });
}

fn apply_snap(hwnd: HWND, snap: &Snap) {
    HIST.with(|h| {
        if let Some(st) = h.borrow_mut().as_mut() {
            st.title = snap.title.clone();
            st.lang = snap.lang;
            st.days = snap.days.clone();
        }
    });
    unsafe {
        apply_style(hwnd, snap.dark, snap.backdrop);
        let _ = InvalidateRect(hwnd, None, false);
    }
}

/// Gọi khi cấu hình (giao diện / hiệu ứng nền / ngôn ngữ) thay đổi từ cửa sổ Options.
/// Chạy ngay trong `App::set_cfg` nên nhận thẳng `&App`, không mượn lại `APP`.
pub fn on_theme_changed(app: &App) {
    let snap = snap_from(app);
    let hwnd = HIST.with(|h| h.borrow().as_ref().map(|s| s.hwnd));
    if let Some(hwnd) = hwnd {
        if unsafe { IsWindow(hwnd).as_bool() } {
            apply_snap(hwnd, &snap);
        }
    }
}

/// Mở cửa sổ Lịch sử lưu lượng (hoặc đưa lên trước nếu đã mở). Trả về HWND mới nếu vừa tạo.
pub fn open(app: &App) -> Option<HWND> {
    unsafe {
        if let Some(h) = app.hist_wnd {
            if IsWindow(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
                style::force_foreground(h);
                return None;
            }
        }
        let snap = snap_from(app);
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let cls = WNDCLASSW { lpfnWndProc: Some(hist_proc), hInstance: hinst, lpszClassName: w!("TrafficBatteryHist"), hIcon: super::app_icon(), hCursor: cursor, ..Default::default() };
        RegisterClassW(&cls);
        let title = wide(&snap.title);
        // WS_POPUP + WS_THICKFRAME: có bóng đổ, bo góc của DWM nhưng không có thanh tiêu đề mặc định.
        let wstyle = WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN;
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("TrafficBatteryHist"), PCWSTR(title.as_ptr()), wstyle, CW_USEDEFAULT, CW_USEDEFAULT, HIST_W, HIST_H, None, None, hinst, None) else {
            return None;
        };
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let (ww, wh) = (style::scale(dpi, HIST_W), style::scale(dpi, HIST_H));
        let _ = SetWindowPos(hwnd, None, 0, 0, ww, wh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        // Đặt giữa vùng làm việc của màn hình đang có con trỏ chuột.
        let mut pt = POINT::default();
        let mon = if GetCursorPos(&mut pt).is_ok() { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) } else { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let x = mi.rcWork.left + (mi.rcWork.right - mi.rcWork.left - ww) / 2;
            let y = mi.rcWork.top + (mi.rcWork.bottom - mi.rcWork.top - wh) / 2;
            let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let (f_caption, f_head, f_body, f_small) = make_fonts(dpi);
        HIST.with(|h| {
            *h.borrow_mut() = Some(HistState {
                hwnd,
                title: snap.title.clone(),
                dpi,
                c: style::colors(snap.dark, false, false, dpi),
                hover: None,
                f_caption,
                f_head,
                f_body,
                f_small,
                days: snap.days.clone(),
                lang: snap.lang,
            });
        });
        let _ = ShowWindow(hwnd, SW_SHOW);
        apply_style(hwnd, snap.dark, snap.backdrop);
        style::force_foreground(hwnd);
        let _ = InvalidateRect(hwnd, None, true);
        Some(hwnd)
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);
    let Some(mut cv) = Canvas::new(w, h) else {
        let _ = EndPaint(hwnd, &ps);
        return;
    };
    let st = HIST.with(|s| s.borrow().as_ref().map(|st| (st.c, st.f_caption, st.f_head, st.f_body, st.f_small, st.hover, st.title.clone(), st.days.clone(), st.lang)));
    let Some((c, f_caption, f_head, f_body, f_small, hover, title, days, lang)) = st else {
        let _ = EndPaint(hwnd, &ps);
        return;
    };
    let dpi = c.dpi;
    let sc = |v: i32| style::scale(dpi, v);
    style::paint_backdrop(&mut cv, &c);
    let pane = RECT { left: sc(8), top: sc(BODY_Y), right: w - sc(8), bottom: h - sc(8) };
    style::fill_round(cv.px(), w, pane, sc(8), c.pane, if c.acrylic { 190 } else { 255 });

    // Thẻ tóm tắt phía trên.
    let hdr = RECT { left: pane.left + sc(16), top: pane.top + sc(14), right: pane.right - sc(16), bottom: pane.top + sc(14 + 58) };
    style::fill_round(cv.px(), w, hdr, sc(6), c.border, if c.acrylic { 220 } else { 255 });
    let inner = RECT { left: hdr.left + 1, top: hdr.top + 1, right: hdr.right - 1, bottom: hdr.bottom - 1 };
    style::fill_round(cv.px(), w, inner, (sc(6) - 1).max(1), c.card, if c.acrylic { 220 } else { 255 });

    let vi = lang == Lang::Vi;
    let tot_d: u64 = days.iter().map(|d| d.1).sum();
    let tot_u: u64 = days.iter().map(|d| d.2).sum();
    let heading = if vi { format!("Lưu lượng {} ngày gần đây", days.len()) } else { format!("Last {} Days Traffic", days.len()) };
    let summary = format!(
        "{}: {}   ·   ↓ {}   ·   ↑ {}",
        tr(lang, Key::AllTime),
        fmt::bytes(tot_d + tot_u),
        fmt::bytes(tot_d),
        fmt::bytes(tot_u)
    );

    // Chú giải (tải xuống / tải lên) căn phải trong thẻ tóm tắt.
    let (l_down, l_up) = (if vi { "Tải xuống" } else { "Download" }, if vi { "Tải lên" } else { "Upload" });
    let (sw, gap, between) = (sc(12), sc(6), sc(18));
    let wd = style::text_width(f_body, l_down);
    let wu = style::text_width(f_body, l_up);
    let total_leg = sw + gap + wd + between + sw + gap + wu;
    let leg_x = hdr.right - sc(14) - total_leg;
    let head_rc = RECT { left: hdr.left + sc(14), top: hdr.top + sc(8), right: (leg_x - sc(12)).max(hdr.left + sc(40)), bottom: hdr.top + sc(32) };
    style::draw_text(&mut cv, f_head, &heading, head_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS, c.text, 255);
    let sum_rc = RECT { left: hdr.left + sc(14), top: hdr.top + sc(33), right: hdr.right - sc(14), bottom: hdr.top + sc(53) };
    style::draw_text(&mut cv, f_body, &summary, sum_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS, c.dim, 255);
    let cy = (hdr.top + hdr.bottom) / 2;
    let mut lx = leg_x;
    let swatch = |x: i32| RECT { left: x, top: cy - sw / 2, right: x + sw, bottom: cy - sw / 2 + sw };
    style::fill_round(cv.px(), w, swatch(lx), sc(3), c.down, 255);
    lx += sw + gap;
    style::draw_text(&mut cv, f_body, l_down, RECT { left: lx, top: cy - sc(10), right: lx + wd + sc(2), bottom: cy + sc(10) }, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, c.text, 255);
    lx += wd + between;
    style::fill_round(cv.px(), w, swatch(lx), sc(3), c.up, 255);
    lx += sw + gap;
    style::draw_text(&mut cv, f_body, l_up, RECT { left: lx, top: cy - sc(10), right: lx + wu + sc(2), bottom: cy + sc(10) }, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, c.text, 255);

    // Biểu đồ cột.
    let (left, right, top, bottom) = (pane.left + sc(72), pane.right - sc(18), hdr.bottom + sc(26), pane.bottom - sc(34));
    let maxv = days.iter().map(|d| d.1.max(d.2)).max().unwrap_or(0).max(1);
    for (frac, label) in [(1.0f64, fmt::bytes(maxv)), (0.5, fmt::bytes(maxv / 2)), (0.0, "0".into())] {
        let y = bottom - ((bottom - top) as f64 * frac) as i32;
        style::fill_solid(cv.px(), w, RECT { left, top: y, right, bottom: y + 1 }, c.grid, 255);
        let lr = RECT { left: pane.left + sc(12), top: y - sc(9), right: left - sc(10), bottom: y + sc(9) };
        style::draw_text(&mut cv, f_small, &label, lr, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, c.dim, 255);
    }
    if days.is_empty() {
        let er = RECT { left, top, right, bottom };
        style::draw_text(&mut cv, f_body, if vi { "Chưa có dữ liệu" } else { "No data yet" }, er, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, c.dim, 255);
    } else {
        let n = days.len() as i32;
        let slot = ((right - left) / n).max(sc(6));
        let bw = (slot / 2 - sc(2)).max(sc(2));
        for (i, (day, d, u)) in days.iter().enumerate() {
            let x = left + i as i32 * slot;
            let hd = ((*d as f64 / maxv as f64) * (bottom - top) as f64).round() as i32;
            let hu = ((*u as f64 / maxv as f64) * (bottom - top) as f64).round() as i32;
            if hd > 0 {
                style::fill_solid(cv.px(), w, RECT { left: x, top: bottom - hd, right: x + bw, bottom }, c.down, 255);
            }
            if hu > 0 {
                style::fill_solid(cv.px(), w, RECT { left: x + bw + sc(1), top: bottom - hu, right: x + 2 * bw + sc(1), bottom }, c.up, 255);
            }
            if i % 5 == 0 && day.len() >= 10 {
                let xr = RECT { left: x - sc(4), top: bottom + sc(8), right: x + slot + sc(4), bottom: bottom + sc(24) };
                style::draw_text(&mut cv, f_small, &day[5..10], xr, DT_CENTER | DT_TOP | DT_SINGLELINE | DT_NOPREFIX, c.dim, 255);
            }
        }
    }

    let active = GetForegroundWindow() == hwnd;
    style::paint_title_bar(&mut cv, w, &c, &Caption { title: &title, active, hover, font: f_caption });
    style::present_canvas(dc, &cv, w, h);
    let _ = EndPaint(hwnd, &ps);
}

fn cap_from_hit(hit: u32) -> Option<u8> {
    if hit == HTMINBUTTON {
        Some(0)
    } else if hit == HTCLOSE {
        Some(1)
    } else {
        None
    }
}

unsafe fn invalidate_title(hwnd: HWND) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let dpi = HIST.with(|h| h.borrow().as_ref().map_or(96, |s| s.dpi));
    rc.bottom = style::scale(dpi, TITLE_H);
    let _ = InvalidateRect(hwnd, Some(&rc), false);
}

fn set_cap_hover(hwnd: HWND, h: Option<u8>) {
    let changed = HIST.with(|s| match s.borrow_mut().as_mut() {
        Some(st) if st.hover != h => {
            st.hover = h;
            true
        }
        _ => false,
    });
    if changed {
        unsafe {
            invalidate_title(hwnd);
        }
    }
}

unsafe extern "system" fn hist_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOVING => {
            super::snap_moving_window(hwnd, lp);
            LRESULT(1)
        }
        WM_NCCALCSIZE => {
            if wp.0 != 0 {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lp.0 as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            let (mw, mh) = (style::scale(dpi, HIST_W), style::scale(dpi, HIST_H));
            mmi.ptMinTrackSize = POINT { x: mw, y: mh };
            mmi.ptMaxTrackSize = POINT { x: mw, y: mh };
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let sx = (lp.0 & 0xFFFF) as i16 as i32;
            let sy = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            let (x, y) = (sx - rc.left, sy - rc.top);
            let dpi = HIST.with(|h| h.borrow().as_ref().map_or(96, |s| s.dpi));
            let (w, th, bw) = (rc.right - rc.left, style::scale(dpi, TITLE_H), style::scale(dpi, CAP_BTN_W));
            let hit = if y >= 0 && y < th && x >= 0 && x < w {
                let from_right = w - x;
                if from_right <= bw {
                    HTCLOSE
                } else if from_right <= 2 * bw {
                    HTMINBUTTON
                } else {
                    HTCAPTION
                }
            } else {
                HTCLIENT
            };
            LRESULT(hit as isize)
        }
        WM_NCMOUSEMOVE => {
            let active = GetForegroundWindow() == hwnd;
            set_cap_hover(hwnd, if active { cap_from_hit(wp.0 as u32) } else { None });
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut t);
            LRESULT(0)
        }
        WM_NCMOUSELEAVE => {
            set_cap_hover(hwnd, None);
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN => {
            let hit = wp.0 as u32;
            if hit == HTCLOSE {
                let _ = SendMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
                LRESULT(0)
            } else if hit == HTMINBUTTON {
                let _ = SendMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        // Không gọi DefWindowProc: tránh Windows vẽ thanh tiêu đề mặc định đè lên vùng khách hàng.
        WM_NCACTIVATE => {
            if wp.0 == 0 {
                set_cap_hover(hwnd, None);
            }
            invalidate_title(hwnd);
            style::keep_backdrop_active(hwnd)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            // Hệ thống đổi giao diện sáng/tối: đọc lại cấu hình hiện tại rồi vẽ lại.
            with_app(|a| {
                let snap = snap_from(a);
                apply_snap(hwnd, &snap);
            });
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            let (ww, wh) = (style::scale(dpi, HIST_W), style::scale(dpi, HIST_H));
            let _ = SetWindowPos(hwnd, None, 0, 0, ww, wh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            with_app(|a| {
                let snap = snap_from(a);
                apply_snap(hwnd, &snap);
            });
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let st = HIST.with(|h| h.borrow_mut().take());
            if let Some(st) = st {
                for f in [st.f_caption, st.f_head, st.f_body, st.f_small] {
                    if !f.is_invalid() {
                        let _ = DeleteObject(f);
                    }
                }
            }
            with_app(|a| {
                if a.hist_wnd == Some(hwnd) {
                    a.hist_wnd = None;
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
