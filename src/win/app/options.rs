//! Cửa sổ Options kiểu Windows 11: thanh tiêu đề tự vẽ, thanh điều hướng trong suốt và nội dung
//! dạng thẻ trên nền Mica/Acrylic. Mỗi thay đổi áp dụng ngay (không cần nút OK).
//!
//! Cửa sổ chính tự vẽ toàn bộ nền (thanh tiêu đề, thanh điều hướng, thẻ) vào một DIB 32-bit
//! premultiplied rồi BitBlt, nên chỗ để alpha = 0 sẽ lộ Mica/Acrylic của DWM phía sau.
//! Các điều khiển gốc (combobox, edit, nút...) là con trực tiếp của cửa sổ chính, đặt trên thẻ đục
//! để GDI vẽ chữ/viền đúng; không có cửa sổ trang đục nào che mất nền.

use super::style::{self, Colors, CAP_BTN_W, TITLE_H};
use super::with_app;
use crate::config::*;
use crate::runcat::{Runner, SpeedSource};
use crate::win::gdi::Canvas;
use crate::win::util::{self, wide};
use std::cell::{Cell, RefCell};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, GetKeyState, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug)]
enum Val {
    B(bool),
    I(i64),
    S(String),
    C(Option<u32>),
}

enum Kind {
    Check,
    Combo(Vec<&'static str>),
    /// NumericUpDown: (min, max, bước).
    Num(i32, i32, u32),
    /// Thanh trượt: (min, max).
    Slider(i32, i32),
    Font,
    Text,
    Color,
}

struct Row {
    tab: usize,
    en: &'static str,
    vi: &'static str,
    kind: Kind,
    get: fn(&Config) -> Val,
    set: fn(&mut Config, Val),
    /// Chỉ bật điều khiển khi điều kiện này đúng.
    when: Option<fn(&Config) -> bool>,
}

impl Row {
    fn when(mut self, f: fn(&Config) -> bool) -> Row {
        self.when = Some(f);
        self
    }
}

macro_rules! chk {
    ($t:expr, $en:expr, $vi:expr, $($f:tt)+) => {
        Row { tab: $t, en: $en, vi: $vi, kind: Kind::Check, get: |c| Val::B(c.$($f)+), set: |c, v| { if let Val::B(b) = v { c.$($f)+ = b } }, when: None }
    };
}
macro_rules! num {
    ($t:expr, $en:expr, $vi:expr, $min:expr, $max:expr, $step:expr, $ty:ty, $($f:tt)+) => {
        Row { tab: $t, en: $en, vi: $vi, kind: Kind::Num($min, $max, $step), get: |c| Val::I(c.$($f)+ as i64), set: |c, v| { if let Val::I(i) = v { c.$($f)+ = i.clamp($min, $max) as $ty } }, when: None }
    };
}
macro_rules! txt {
    ($t:expr, $en:expr, $vi:expr, $($f:tt)+) => {
        Row { tab: $t, en: $en, vi: $vi, kind: Kind::Text, get: |c| Val::S(c.$($f)+.clone()), set: |c, v| { if let Val::S(s) = v { c.$($f)+ = s } }, when: None }
    };
}
macro_rules! col {
    ($t:expr, $en:expr, $vi:expr, $($f:tt)+) => {
        Row { tab: $t, en: $en, vi: $vi, kind: Kind::Color, get: |c| Val::C(c.$($f)+), set: |c, v| { if let Val::C(x) = v { c.$($f)+ = x } }, when: None }
    };
}

fn idx(v: Val) -> usize {
    if let Val::I(i) = v {
        i.max(0) as usize
    } else {
        0
    }
}

const TABS_EN: [&str; 7] = ["General", "Items", "Format", "Labels", "Window", "Alerts", "RunCat 365"];
const TABS_VI: [&str; 7] = ["Chung", "Mục hiển thị", "Định dạng", "Nhãn", "Cửa sổ", "Cảnh báo", "RunCat 365"];

fn rows() -> Vec<Row> {
    vec![
        // 0: General
        Row { when: None, tab: 0, en: "Language", vi: "Ngôn ngữ", kind: Kind::Combo(vec!["Automatic / Tự động", "English", "Tiếng Việt"]),
            get: |c| Val::I(match c.lang { Lang::Auto => 0, Lang::En => 1, Lang::Vi => 2 }),
            set: |c, v| c.lang = match idx(v) { 1 => Lang::En, 2 => Lang::Vi, _ => Lang::Auto } },
        Row { when: None, tab: 0, en: "Theme", vi: "Giao diện", kind: Kind::Combo(vec!["Follow Windows", "Light", "Dark"]),
            get: |c| Val::I(match c.theme { Theme::Auto => 0, Theme::Light => 1, Theme::Dark => 2 }),
            set: |c, v| c.theme = match idx(v) { 1 => Theme::Light, 2 => Theme::Dark, _ => Theme::Auto } },
        Row { when: None, tab: 0, en: "Options window backdrop", vi: "Hiệu ứng nền cửa sổ này", kind: Kind::Combo(vec!["Mica", "Acrylic", "Off"]),
            get: |c| Val::I(match c.backdrop { Backdrop::Mica => 0, Backdrop::Acrylic => 1, Backdrop::None => 2 }),
            set: |c, v| c.backdrop = match idx(v) { 1 => Backdrop::Acrylic, 2 => Backdrop::None, _ => Backdrop::Mica } },
        num!(0, "Update interval (ms)", "Chu kỳ cập nhật (ms)", 200, 60000, 100, u32, interval_ms),
        chk!(0, "Show tooltip on hover", "Hiện tooltip khi rê chuột", show_tooltip),
        Row { when: None, tab: 0, en: "Double-click action", vi: "Khi nhấp đúp", kind: Kind::Combo(vec!["Nothing", "Options", "Traffic history", "Task Manager"]),
            get: |c| Val::I(match c.dbl_click { DblClick::None => 0, DblClick::Options => 1, DblClick::History => 2, DblClick::TaskManager => 3 }),
            set: |c, v| c.dbl_click = match idx(v) { 1 => DblClick::Options, 2 => DblClick::History, 3 => DblClick::TaskManager, _ => DblClick::None } },
        Row { when: None, tab: 0, en: "Start with Windows", vi: "Khởi động cùng Windows", kind: Kind::Check,
            get: |_| Val::B(util::autostart_enabled()), set: |_, v| { if let Val::B(b) = v { util::set_autostart(b) } } },
        chk!(0, "Tray icon per device", "Icon khay cho từng thiết bị", tray_icons),
        chk!(0, "Low battery notification", "Thông báo pin yếu", low_battery_alert),
        num!(0, "Low battery threshold (%)", "Ngưỡng pin yếu (%)", 1, 90, 1, u8, low_battery).when(|c| c.low_battery_alert),
        // 1: Items
        chk!(1, "Network speed (up / down)", "Tốc độ mạng (tải lên / xuống)", show_net),
        chk!(1, "Swap up and down", "Đổi chỗ tải lên / tải xuống", swap_up_down),
        chk!(1, "Total speed", "Tổng tốc độ", show_total_speed),
        chk!(1, "CPU usage", "CPU", show_cpu),
        chk!(1, "Memory", "Bộ nhớ (RAM)", show_mem),
        chk!(1, "GPU usage", "GPU", show_gpu),
        chk!(1, "Temperatures (CPU / GPU)", "Nhiệt độ (CPU / GPU)", show_temp),
        chk!(1, "Today's traffic", "Lưu lượng hôm nay", show_today),
        chk!(1, "This month's traffic", "Lưu lượng tháng này", show_month),
        chk!(1, "Storage usage (primary drive)", "Dung lượng ổ đĩa (ổ chính)", show_storage),
        chk!(1, "Device battery", "Pin thiết bị", show_battery),
        chk!(1, "Usage bars (CPU / RAM / GPU)", "Thanh sử dụng (CPU / RAM / GPU)", show_bars),
        // 2: Format
        Row { when: None, tab: 2, en: "Speed unit", vi: "Đơn vị tốc độ", kind: Kind::Combo(vec!["Auto", "KB/s", "MB/s"]),
            get: |c| Val::I(match c.speed_unit { SpeedUnit::Auto => 0, SpeedUnit::Kb => 1, SpeedUnit::Mb => 2 }),
            set: |c, v| c.speed_unit = match idx(v) { 1 => SpeedUnit::Kb, 2 => SpeedUnit::Mb, _ => SpeedUnit::Auto } },
        chk!(2, "Short mode (fewer decimals)", "Chế độ gọn (ít số lẻ)", speed_short),
        chk!(2, "Hide unit", "Ẩn đơn vị", hide_unit),
        chk!(2, "Hide percent sign", "Ẩn dấu %", hide_percent),
        chk!(2, "Space between value and unit", "Dấu cách giữa số và đơn vị", sep_space),
        Row { when: None, tab: 2, en: "Memory display", vi: "Hiển thị bộ nhớ", kind: Kind::Combo(vec!["Percent", "Used", "Available"]),
            get: |c| Val::I(match c.mem_display { MemDisplay::Percent => 0, MemDisplay::Used => 1, MemDisplay::Available => 2 }),
            set: |c, v| c.mem_display = match idx(v) { 1 => MemDisplay::Used, 2 => MemDisplay::Available, _ => MemDisplay::Percent } },
        Row { when: None, tab: 2, en: "Font", vi: "Font chữ", kind: Kind::Font, get: |c| Val::S(c.font_name.clone()), set: |c, v| { if let Val::S(s) = v { c.font_name = s } } },
        num!(2, "Font size (px at 100%)", "Cỡ chữ (px ở 100%)", 8, 48, 1, i32, font_size),
        col!(2, "Text color", "Màu chữ", text_color),
        col!(2, "Background color (floating)", "Màu nền (cửa sổ nổi)", back_color),
        // 3: Labels
        txt!(3, "Upload label", "Nhãn tải lên", labels.up),
        txt!(3, "Download label", "Nhãn tải xuống", labels.down),
        txt!(3, "Total speed label", "Nhãn tổng tốc độ", labels.total),
        txt!(3, "CPU label", "Nhãn CPU", labels.cpu),
        txt!(3, "Memory label", "Nhãn RAM", labels.mem),
        txt!(3, "GPU label", "Nhãn GPU", labels.gpu),
        txt!(3, "Today's traffic label", "Nhãn lưu lượng hôm nay", labels.today),
        txt!(3, "Month's traffic label", "Nhãn lưu lượng tháng", labels.month),
        // 4: Window
        Row { when: None, tab: 4, en: "Show on", vi: "Hiển thị trên", kind: Kind::Combo(vec!["Taskbar", "Floating window"]),
            get: |c| Val::I(if c.mode == Mode::Taskbar { 0 } else { 1 }),
            set: |c, v| c.mode = if idx(v) == 0 { Mode::Taskbar } else { Mode::Floating } },
        chk!(4, "Taskbar: place at the left edge", "Taskbar: đặt ở mép trái", tbar_left).when(|c| c.mode == Mode::Taskbar),
        Row { when: None, tab: 4, en: "Rows", vi: "Số hàng", kind: Kind::Combo(vec!["1 row", "2 rows"]),
            get: |c| Val::I(c.rows.clamp(1, 2) as i64 - 1), set: |c, v| c.rows = idx(v) as u8 + 1 },
        num!(4, "Item spacing (px)", "Khoảng cách giữa mục (px)", 0, 60, 1, i32, item_space),
        chk!(4, "Hide when an app is fullscreen", "Ẩn khi có ứng dụng toàn màn hình", hide_fullscreen),
        Row { tab: 4, en: "Floating opacity", vi: "Độ đục cửa sổ nổi", kind: Kind::Slider(20, 255), get: |c| Val::I(c.opacity as i64),
            set: |c, v| { if let Val::I(i) = v { c.opacity = i.clamp(20, 255) as u8 } }, when: Some(|c| c.mode == Mode::Floating) },
        chk!(4, "Floating: always on top", "Cửa sổ nổi: luôn ở trên", always_on_top).when(|c| c.mode == Mode::Floating),
        chk!(4, "Floating: lock position", "Cửa sổ nổi: khóa vị trí", lock_pos).when(|c| c.mode == Mode::Floating),
        chk!(4, "Floating: mouse click-through", "Cửa sổ nổi: chuột xuyên qua", mouse_penetrate).when(|c| c.mode == Mode::Floating),
        // 5: Alerts
        chk!(5, "Warn when today's traffic exceeds", "Cảnh báo khi lưu lượng hôm nay vượt", traffic_tip),
        num!(5, "Daily limit (MB)", "Mức lưu lượng (MB)", 1, 10_000_000, 100, u32, traffic_tip_mb).when(|c| c.traffic_tip),
        chk!(5, "Warn when memory usage exceeds", "Cảnh báo khi RAM vượt", mem_tip),
        num!(5, "Memory limit (%)", "Mức RAM (%)", 10, 99, 1, u8, mem_tip_pct).when(|c| c.mem_tip),
        // 6: RunCat 365
        chk!(6, "Show animated runner on widget", "Hiện nhân vật chạy trên widget", runcat_widget),
        chk!(6, "Animate system tray icon", "Chạy icon RunCat ở khay hệ thống", runcat_tray),
        Row { when: None,
            tab: 6,
            en: "Runner character",
            vi: "Nhân vật chạy",
            kind: Kind::Combo(vec![
                "Cat (RunCat)",
                "Party Parrot",
                "Galloping Horse",
                "Rocket",
                "Steaming Coffee",
            ]),
            get: |c| Val::I(c.runcat_runner.index() as i64),
            set: |c, v| {
                c.runcat_runner = Runner::from_index(idx(v));
                c.runcat_custom = None;
            },
        },
        Row { when: None,
            tab: 6,
            en: "Animation speed follows",
            vi: "Tốc độ chạy theo",
            kind: Kind::Combo(vec!["CPU", "Memory (RAM)", "GPU", "Network"]),
            get: |c| Val::I(c.runcat_source.index() as i64),
            set: |c, v| c.runcat_source = SpeedSource::from_index(idx(v)),
        },
        Row { when: None,
            tab: 6,
            en: "FPS max limit",
            vi: "Giới hạn FPS tối đa",
            kind: Kind::Combo(vec!["Unlimited (40 FPS)", "30 FPS", "20 FPS", "10 FPS"]),
            get: |c| Val::I(match c.runcat_fps_limit { 30 => 1, 20 => 2, 10 => 3, _ => 0 }),
            set: |c, v| c.runcat_fps_limit = match idx(v) { 1 => 30, 2 => 20, 3 => 10, _ => 0 },
        },
    ]
}

// Kích thước logic (px ở 96 DPI).
const CLIENT_W: i32 = 820;
const CLIENT_H: i32 = 576;
/// Cao toàn bộ cửa sổ = thanh tiêu đề + vùng nội dung.
const WIN_H: i32 = TITLE_H + CLIENT_H;
/// Gốc của vùng nội dung (dưới thanh tiêu đề).
const BODY_Y: i32 = TITLE_H + 4;
const NAV_W: i32 = 196;
const NAV_TOP: i32 = 8;
const NAV_ITEM_H: i32 = 40;
const ROW_TOP: i32 = 60;
const ROW_PITCH: i32 = 40;
const ROW_H: i32 = 36;
const CARD_X: i32 = 16;
const CARD_W: i32 = 584;
const CTRL_X: i32 = 348;
const CTRL_W: i32 = 240;

const WM_REBUILD: u32 = WM_APP + 1;
const WM_MOUSELEAVE_: u32 = 0x02A3;
// Hằng số Win32 mà crate `windows` không xuất.
const SS_RIGHT_: u32 = 0x0002;
const SS_CENTERIMAGE_: u32 = 0x0200;
const TBM_GETPOS_: u32 = WM_USER;

/// Biểu tượng Segoe MDL2 Assets cho từng trang.
const ICONS: [&str; 7] = ["\u{E713}", "\u{E71D}", "\u{E8D2}", "\u{E8EC}", "\u{E7F4}", "\u{EA8F}", "\u{E768}"];

/// Bảng màu (0xRRGGBB) và brush tương ứng; tách khỏi State để hàm vẽ không phải mượn State.
#[derive(Clone, Copy, Default)]
struct Pal {
    dark: bool,
    glass: bool,
    acrylic: bool,
    dpi: i32,
    bg: u32,
    /// Nền đục của khung nội dung (bên phải thanh điều hướng, dưới thanh tiêu đề).
    pane: u32,
    card: u32,
    border: u32,
    text: u32,
    dim: u32,
    field: u32,
    accent: u32,
    br_bg: HBRUSH,
    br_card: HBRUSH,
    br_field: HBRUSH,
    font: HFONT,
    title: HFONT,
    caption: HFONT,
}

thread_local! {
    static PAL: Cell<Pal> = Cell::new(Pal::default());
    static OPTS: RefCell<Option<State>> = const { RefCell::new(None) };
    /// Nhãn đang bị làm mờ (điều khiển đi kèm đang tắt).
    static DIM: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

struct State {
    hwnd: HWND,
    rows: Vec<Row>,
    ctrls: Vec<HWND>,
    /// Điều khiển phụ của mỗi hàng: nhãn, updown / số % / nút mặc định.
    labels: Vec<HWND>,
    extras: Vec<HWND>,
    fonts: Vec<String>,
    names: [&'static str; 7],
    /// Tiêu đề cửa sổ (vẽ trên thanh tiêu đề tự vẽ) + tên tab đang chọn.
    title: String,
    sel: usize,
    hover: Option<usize>,
    /// Nút thanh tiêu đề đang được rê chuột: 0 = thu nhỏ, 1 = đóng.
    cap_hover: Option<u8>,
    init: bool,
}

fn state_hwnd() -> Option<HWND> {
    OPTS.with(|o| o.try_borrow().ok()?.as_ref().map(|s| s.hwnd))
}

fn colorref(c: u32) -> COLORREF {
    style::colorref(c)
}

fn scale(v: i32) -> i32 {
    style::scale(PAL.with(|p| p.get().dpi), v)
}

unsafe fn mk_font(px: i32, weight: i32, face: &str, quality: u32) -> HFONT {
    style::mk_font(px, weight, face, quality)
}

impl Pal {
    fn cols(&self) -> Colors {
        Colors { dark: self.dark, glass: self.glass, acrylic: self.acrylic, dpi: self.dpi, bg: self.bg, pane: self.pane, card: self.card, border: self.border, text: self.text, dim: self.dim, field: self.field, accent: self.accent, ..Default::default() }
    }
}

/// Dựng lại bảng màu, brush và font theo theme / DPI, rồi áp hiệu ứng nền cho cửa sổ.
unsafe fn apply_theme(hwnd: HWND, theme: Theme, backdrop: Backdrop) {
    let old = PAL.with(|p| p.get());
    let dark = style::theme_dark(theme);
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;

    // Kéo giãn khung DWM phủ thanh tiêu đề + cột điều hướng và viền mỏng quanh khung nội dung,
    // đủ để lộ Mica/Acrylic phía sau các góc bo của khung nội dung. Phần khung nội dung và các thẻ
    // do ta vẽ đục nên control gốc (combobox, edit, nhãn) vẫn hiển thị đúng ở cả theme sáng.
    // Khi tắt hiệu ứng (hoặc Windows cũ), apply_backdrop trả khung về 0 và ta tự vẽ nền đặc.
    let mg = MARGINS {
        cxLeftWidth: style::scale(dpi, NAV_W + 8),
        cxRightWidth: style::scale(dpi, 16),
        cyTopHeight: style::scale(dpi, BODY_Y),
        cyBottomHeight: style::scale(dpi, 16),
    };
    let glass = style::apply_backdrop(hwnd, dark, backdrop, mg);
    let c = style::colors(dark, glass, backdrop == Backdrop::Acrylic, dpi);
    let ct = CLEARTYPE_QUALITY.0 as u32;
    // Chữ tự vẽ lên nền trong suốt dùng font không khử răng cưa màu để lấy mặt nạ alpha sạch.
    let aa = ANTIALIASED_QUALITY.0 as u32;
    let pal = Pal {
        dark: c.dark,
        glass: c.glass,
        acrylic: c.acrylic,
        dpi,
        bg: c.bg,
        pane: c.pane,
        card: c.card,
        border: c.border,
        text: c.text,
        dim: c.dim,
        field: c.field,
        accent: c.accent,
        br_bg: CreateSolidBrush(colorref(c.bg)),
        br_card: CreateSolidBrush(colorref(c.card)),
        br_field: CreateSolidBrush(colorref(c.field)),
        font: if old.dpi == dpi { old.font } else { mk_font(14 * dpi / 96, 400, "Segoe UI", ct) },
        title: if old.dpi == dpi { old.title } else { mk_font(20 * dpi / 96, 600, "Segoe UI", aa) },
        caption: if old.dpi == dpi { old.caption } else { mk_font(13 * dpi / 96, 600, "Segoe UI", aa) },
    };
    PAL.with(|p| p.set(pal));
    for b in [old.br_bg, old.br_card, old.br_field] {
        if !b.is_invalid() {
            let _ = DeleteObject(b);
        }
    }
    if old.dpi != dpi {
        for f in [old.font, old.title, old.caption] {
            if !f.is_invalid() {
                let _ = DeleteObject(f);
            }
        }
    }
}

/// Áp theme tối / sáng cho mọi control con.
unsafe fn theme_controls(st: &State) {
    let dark = PAL.with(|p| p.get().dark);
    let explorer = if dark { w!("DarkMode_Explorer") } else { w!("Explorer") };
    let cfd = if dark { w!("DarkMode_CFD") } else { w!("CFD") };
    for (i, r) in st.rows.iter().enumerate() {
        let c = st.ctrls[i];
        let class = match r.kind {
            Kind::Combo(_) | Kind::Font | Kind::Num(..) => cfd,
            _ => explorer,
        };
        let _ = SetWindowTheme(c, class, PCWSTR::null());
        if !st.extras[i].is_invalid() {
            let _ = SetWindowTheme(st.extras[i], explorer, PCWSTR::null());
        }
        if matches!(r.kind, Kind::Combo(_) | Kind::Font) {
            let mut info = COMBOBOXINFO { cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32, ..Default::default() };
            if GetComboBoxInfo(c, &mut info).is_ok() {
                let _ = SetWindowTheme(info.hwndList, explorer, PCWSTR::null());
            }
        }
    }
    let _ = RedrawWindow(st.hwnd, None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
}

#[allow(clippy::too_many_arguments)]
unsafe fn mk(class: PCWSTR, text: &str, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32, parent: HWND, id: usize) -> HWND {
    let t = wide(text);
    let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
    let hwnd = CreateWindowExW(
        ex,
        class,
        PCWSTR(t.as_ptr()),
        WS_CHILD | WS_VISIBLE | style,
        scale(x),
        scale(y),
        scale(w),
        scale(h),
        parent,
        HMENU(id as *mut core::ffi::c_void),
        hinst,
        None,
    )
    .unwrap_or_default();
    let font = PAL.with(|p| p.get().font);
    SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    hwnd
}

fn color_text(c: Option<u32>, vi: bool) -> String {
    match c {
        Some(v) => format!("#{:06X}", v & 0xFFFFFF),
        None => (if vi { "Mặc định" } else { "Default" }).to_string(),
    }
}

unsafe fn set_text(h: HWND, s: &str) {
    let t = wide(s);
    let _ = SetWindowTextW(h, PCWSTR(t.as_ptr()));
}

unsafe fn get_text(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(h, &mut buf);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Danh sách họ font đã cài (bỏ font dọc bắt đầu bằng '@').
unsafe fn system_fonts() -> Vec<String> {
    unsafe extern "system" fn each(lf: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, out: LPARAM) -> i32 {
        let out = &mut *(out.0 as *mut std::collections::BTreeSet<String>);
        let name = &(*lf).lfFaceName;
        let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        let s = String::from_utf16_lossy(&name[..n]);
        if !s.is_empty() && !s.starts_with('@') {
            out.insert(s);
        }
        1
    }
    let mut set = std::collections::BTreeSet::<String>::new();
    let hdc = GetDC(None);
    let lf = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
    EnumFontFamiliesExW(hdc, &lf, Some(each), LPARAM(&mut set as *mut _ as isize), 0);
    ReleaseDC(None, hdc);
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

/// Bản tiếng Việt của các mục trong danh sách chọn (tên riêng / đơn vị giữ nguyên).
fn item_vi(en: &'static str) -> &'static str {
    match en {
        "Follow Windows" => "Theo Windows",
        "Light" => "Sáng",
        "Dark" => "Tối",
        "Off" => "Tắt",
        "Nothing" => "Không làm gì",
        "Options" => "Tùy chọn",
        "Traffic history" => "Lịch sử lưu lượng",
        "Auto" => "Tự động",
        "Percent" => "Phần trăm",
        "Used" => "Đã dùng",
        "Available" => "Còn trống",
        "Floating window" => "Cửa sổ nổi",
        "1 row" => "1 hàng",
        "2 rows" => "2 hàng",
        "Memory (RAM)" => "Bộ nhớ (RAM)",
        "Network" => "Mạng",
        "Unlimited (40 FPS)" => "Không giới hạn (40 FPS)",
        other => other,
    }
}

unsafe fn combo_fill<S: AsRef<str>>(c: HWND, items: &[S]) {
    for it in items {
        let t = wide(it.as_ref());
        SendMessageW(c, CB_ADDSTRING, WPARAM(0), LPARAM(t.as_ptr() as isize));
    }
}

unsafe fn fill_row(c: HWND, kind: &Kind, vi: bool, fonts: &[String]) {
    SendMessageW(c, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
    match kind {
        Kind::Combo(items) => combo_fill(c, &items.iter().map(|s| if vi { item_vi(s) } else { s }).collect::<Vec<_>>()),
        Kind::Font => combo_fill(c, fonts),
        _ => {}
    }
}

/// Đổi ngôn ngữ ngay trên cửa sổ đang mở (giữ trang, vị trí và focus).
unsafe fn relabel(lang: Lang) {
    let vi = lang == Lang::Vi;
    let names = if vi { TABS_VI } else { TABS_EN };
    let window_title = crate::i18n::tr(lang, crate::i18n::Key::Options).trim_end_matches('…').to_string();
    // Lấy danh sách việc cần làm rồi nhả borrow trước khi gửi thông điệp.
    let mut texts: Vec<(HWND, &str)> = Vec::new();
    let mut combos: Vec<(HWND, Kind)> = Vec::new();
    let Some((hwnd, fonts)) = OPTS.with(|o| {
        let mut b = o.borrow_mut();
        let st = b.as_mut()?;
        st.init = true;
        st.names = names;
        st.title = window_title.clone();
        for (i, r) in st.rows.iter().enumerate() {
            let label = if vi { r.vi } else { r.en };
            match &r.kind {
                Kind::Check => texts.push((st.ctrls[i], label)),
                _ => texts.push((st.labels[i], label)),
            }
            match &r.kind {
                Kind::Combo(items) => combos.push((st.ctrls[i], Kind::Combo(items.clone()))),
                Kind::Color => texts.push((st.extras[i], if vi { "Mặc định" } else { "Default" })),
                _ => {}
            }
        }
        Some((st.hwnd, st.fonts.clone()))
    }) else {
        return;
    };
    set_text(hwnd, &window_title);
    for (h, t) in texts {
        set_text(h, t);
    }
    for (c, k) in combos {
        fill_row(c, &k, vi, &fonts);
    }
    let _ = RedrawWindow(hwnd, None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
}

/// Đồng bộ mọi điều khiển theo cấu hình hiện tại (và bật/tắt theo điều kiện).
unsafe fn refresh(cfg: &Config, vi: bool) {
    // Sao chép thông tin ra ngoài để không giữ borrow khi gửi thông điệp.
    let Some(items) = OPTS.with(|o| {
        let mut b = o.borrow_mut();
        let st = b.as_mut()?;
        st.init = true;
        Some(
            st.rows
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let v = (r.get)(cfg);
                    let sel = match (&r.kind, &v) {
                        (Kind::Font, Val::S(s)) => st.fonts.iter().position(|x| x.eq_ignore_ascii_case(s)),
                        (Kind::Combo(_), v) => Some(idx(v.clone())),
                        _ => None,
                    };
                    let kind = match r.kind {
                        Kind::Check => 0,
                        Kind::Combo(_) | Kind::Font => 1,
                        Kind::Num(..) => 2,
                        Kind::Slider(..) => 3,
                        Kind::Text => 4,
                        Kind::Color => 5,
                    };
                    (kind, st.ctrls[i], st.labels[i], st.extras[i], v, sel, r.when.map_or(true, |f| f(cfg)))
                })
                .collect::<Vec<_>>(),
        )
    }) else {
        return;
    };

    DIM.with(|d| d.borrow_mut().clear());
    let focus = GetFocus();
    for (kind, c, label, extra, v, sel, on) in items {
        match (kind, v) {
            (0, Val::B(b)) => {
                SendMessageW(c, BM_SETCHECK, WPARAM(if b { BST_CHECKED.0 as usize } else { 0 }), LPARAM(0));
            }
            (1, _) => {
                SendMessageW(c, CB_SETCURSEL, WPARAM(sel.unwrap_or(usize::MAX)), LPARAM(0));
            }
            // Không ghi đè ô người dùng đang gõ.
            (2, Val::I(n)) if c != focus => {
                SendMessageW(extra, UDM_SETPOS32, WPARAM(0), LPARAM(n as isize));
                set_text(c, &n.to_string());
            }
            (3, Val::I(n)) => {
                SendMessageW(c, TBM_SETPOS, WPARAM(1), LPARAM(n as isize));
                set_text(extra, &format!("{}%", (n * 100 + 127) / 255));
            }
            (4, Val::S(s)) if c != focus => set_text(c, &s),
            (5, Val::C(col)) => {
                set_text(c, &color_text(col, vi));
                let _ = EnableWindow(extra, col.is_some());
                let _ = InvalidateRect(c, None, true);
            }
            _ => {}
        }
        let _ = EnableWindow(c, on);
        if matches!(kind, 2) {
            let _ = EnableWindow(extra, on);
        }
        if !on && !label.is_invalid() {
            DIM.with(|d| d.borrow_mut().push(label.0 as isize));
        }
        if !label.is_invalid() {
            let _ = InvalidateRect(label, None, true);
        }
    }
    OPTS.with(|o| {
        if let Some(st) = o.borrow_mut().as_mut() {
            st.init = false;
        }
    });
}

pub fn open(lang: Lang, cfg: Config) {
    if let Some(h) = state_hwnd() {
        unsafe {
            if IsWindow(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
                return;
            }
        }
    }
    let vi = lang == Lang::Vi;

    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES | ICC_UPDOWN_CLASS | ICC_STANDARD_CLASSES | ICC_WIN95_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let proc_: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = opts_proc;
        let cls = WNDCLASSW { lpfnWndProc: Some(proc_), hInstance: hinst, lpszClassName: w!("TrafficBatteryOpts"), hIcon: super::app_icon(), hCursor: cursor, ..Default::default() };
        RegisterClassW(&cls);

        let title_text = crate::i18n::tr(lang, crate::i18n::Key::Options).trim_end_matches('…').to_string();
        let title = wide(&title_text);
        // Dùng WS_POPUP thay cho WS_OVERLAPPED: với WS_OVERLAPPED + WS_THICKFRAME, Windows tự thêm
        // WS_CAPTION và DWM vẫn vẽ thanh tiêu đề gốc đè lên vùng khách hàng. WS_POPUP + WS_THICKFRAME
        // vẫn có bóng đổ, bo góc, hít cạnh và hoạt ảnh thu nhỏ của DWM, còn WM_NCCALCSIZE trả 0 để
        // toàn bộ cửa sổ là vùng khách hàng do ta tự vẽ.
        let style = WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN;
        let Ok(hwnd) = CreateWindowExW(WS_EX_CONTROLPARENT, w!("TrafficBatteryOpts"), PCWSTR(title.as_ptr()), style, CW_USEDEFAULT, CW_USEDEFAULT, 800, 600, None, None, hinst, None) else {
            return;
        };
        apply_theme(hwnd, cfg.theme, cfg.backdrop);
        let (ww, wh) = (scale(CLIENT_W), scale(WIN_H));
        // Không còn viền chuẩn nên kích thước ngoài = kích thước khách hàng (820 x 576 logic).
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

        let names = if vi { TABS_VI } else { TABS_EN };
        let rows = rows();
        let mut fonts = system_fonts();
        if !fonts.iter().any(|f| f.eq_ignore_ascii_case(&cfg.font_name)) {
            fonts.insert(0, cfg.font_name.clone());
        }
        let (mut ctrls, mut labels, mut extras) = (Vec::new(), Vec::new(), Vec::new());
        let mut y_by_tab = vec![ROW_TOP; names.len()];
        let none = WINDOW_EX_STYLE(0);
        // Mọi điều khiển là con trực tiếp của cửa sổ chính (không có cửa sổ trang đục che nền),
        // để nền Mica/Acrylic do cửa sổ chính vẽ hiện xuyên qua các khe giữa những thẻ.
        let (ox, oy) = (NAV_W, BODY_Y);
        for (i, r) in rows.iter().enumerate() {
            let y = y_by_tab[r.tab];
            y_by_tab[r.tab] += ROW_PITCH;
            let label = if vi { r.vi } else { r.en };
            let id = 6000 + i;
            let mut lab = HWND::default();
            let mut extra = HWND::default();
            if !matches!(r.kind, Kind::Check) {
                // Nhãn đứng ngay trước control để trình đọc màn hình lấy làm tên.
                lab = mk(w!("STATIC"), label, WINDOW_STYLE(SS_CENTERIMAGE_), none, ox + CARD_X + 14, oy + y + 2, CTRL_X - CARD_X - 24, ROW_H - 4, hwnd, 0);
            }
            let cy = y + 5;
            let c = match &r.kind {
                // Cả thẻ là một nút bật/tắt (vẽ công tắc bằng custom draw).
                Kind::Check => mk(w!("BUTTON"), label, WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32), none, ox + CARD_X + 3, oy + y + 3, CARD_W - 6, ROW_H - 6, hwnd, id),
                Kind::Combo(_) | Kind::Font => {
                    let c = mk(w!("COMBOBOX"), "", WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32), none, ox + CTRL_X, oy + cy, CTRL_W, 320, hwnd, id);
                    fill_row(c, &r.kind, vi, &fonts);
                    c
                }
                Kind::Num(min, max, step) => {
                    let c = mk(w!("EDIT"), "", WS_TABSTOP | WS_BORDER | WINDOW_STYLE((ES_AUTOHSCROLL | ES_NUMBER) as u32), none, ox + CTRL_X + CTRL_W - 130, oy + cy, 130, 26, hwnd, id);
                    let ud = UDS_SETBUDDYINT | UDS_ALIGNRIGHT | UDS_ARROWKEYS | UDS_NOTHOUSANDS | UDS_HOTTRACK;
                    extra = mk(w!("msctls_updown32"), "", WINDOW_STYLE(ud), none, 0, 0, 0, 0, hwnd, 8000 + i);
                    SendMessageW(extra, UDM_SETBUDDY, WPARAM(c.0 as usize), LPARAM(0));
                    SendMessageW(extra, UDM_SETRANGE32, WPARAM(*min as usize), LPARAM(*max as isize));
                    let acc = [UDACCEL { nSec: 0, nInc: *step }, UDACCEL { nSec: 2, nInc: *step * 5 }];
                    SendMessageW(extra, UDM_SETACCEL, WPARAM(acc.len()), LPARAM(acc.as_ptr() as isize));
                    c
                }
                Kind::Slider(min, max) => {
                    let c = mk(w!("msctls_trackbar32"), "", WS_TABSTOP | WINDOW_STYLE(TBS_HORZ | TBS_NOTICKS), none, ox + CTRL_X, oy + cy, CTRL_W - 50, 26, hwnd, id);
                    SendMessageW(c, TBM_SETRANGEMIN, WPARAM(0), LPARAM(*min as isize));
                    SendMessageW(c, TBM_SETRANGEMAX, WPARAM(1), LPARAM(*max as isize));
                    extra = mk(w!("STATIC"), "", WINDOW_STYLE(SS_CENTERIMAGE_ | SS_RIGHT_), none, ox + CTRL_X + CTRL_W - 46, oy + cy, 46, 26, hwnd, 0);
                    c
                }
                Kind::Text => mk(w!("EDIT"), "", WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32), none, ox + CTRL_X, oy + cy, CTRL_W, 26, hwnd, id),
                Kind::Color => {
                    let c = mk(w!("BUTTON"), "", WS_TABSTOP, none, ox + CTRL_X, oy + cy, 140, 26, hwnd, id);
                    extra = mk(w!("BUTTON"), if vi { "Mặc định" } else { "Default" }, WS_TABSTOP, none, ox + CTRL_X + 148, oy + cy, CTRL_W - 148, 26, hwnd, 7000 + i);
                    c
                }
            };
            if r.tab != 0 {
                let _ = ShowWindow(c, SW_HIDE);
                if !lab.is_invalid() {
                    let _ = ShowWindow(lab, SW_HIDE);
                }
                if !extra.is_invalid() {
                    let _ = ShowWindow(extra, SW_HIDE);
                }
            }
            ctrls.push(c);
            labels.push(lab);
            extras.push(extra);
        }
        OPTS.with(|o| {
            *o.borrow_mut() = Some(State { hwnd, rows, ctrls, labels, extras, fonts, names, title: title_text, sel: 0, hover: None, cap_hover: None, init: true });
        });
        OPTS.with(|o| {
            if let Some(st) = o.borrow().as_ref() {
                theme_controls(st);
            }
        });
        refresh(&cfg, vi);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn select_page(sel: usize) {
    let Some((items, hwnd)) = OPTS.with(|o| {
        let mut b = o.borrow_mut();
        let st = b.as_mut()?;
        st.sel = sel.min(st.names.len() - 1);
        st.hover = None;
        let sel = st.sel;
        let items = st
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (st.ctrls[i], st.labels[i], st.extras[i], r.tab == sel))
            .collect::<Vec<_>>();
        Some((items, st.hwnd))
    }) else {
        return;
    };
    unsafe {
        // Mọi điều khiển là con trực tiếp của cửa sổ chính; đổi trang chỉ cần ẩn/hiện theo tab.
        for (c, label, extra, on) in items {
            let cmd = if on { SW_SHOW } else { SW_HIDE };
            let _ = ShowWindow(c, cmd);
            if !label.is_invalid() {
                let _ = ShowWindow(label, cmd);
            }
            if !extra.is_invalid() {
                let _ = ShowWindow(extra, cmd);
            }
        }
        let _ = InvalidateRect(hwnd, None, false);
    }
}

/// Phím Tab / mũi tên như hộp thoại; Ctrl+Tab, Ctrl+Shift+Tab đổi trang.
pub fn pre_translate(msg: &MSG) -> bool {
    let Some(hwnd) = state_hwnd() else { return false };
    unsafe {
        if msg.hwnd != hwnd && !IsChild(hwnd, msg.hwnd).as_bool() {
            return false;
        }
        if msg.message == WM_KEYDOWN && msg.wParam.0 == 0x09 && GetKeyState(0x11) < 0 {
            let back = GetKeyState(0x10) < 0;
            let next = OPTS.with(|o| o.borrow().as_ref().map(|s| (s.sel + if back { s.names.len() - 1 } else { 1 }) % s.names.len()));
            if let Some(n) = next {
                select_page(n);
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(hwnd);
            }
            return true;
        }
        IsDialogMessageW(hwnd, msg).as_bool()
    }
}

/// Đọc giá trị hiện tại của điều khiển `i` (None nếu chưa hợp lệ, vd ô số đang trống).
unsafe fn read(kind: u8, c: HWND, list: &[String]) -> Option<Val> {
    let cursel = || usize::try_from(SendMessageW(c, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0).ok();
    Some(match kind {
        0 => Val::B(SendMessageW(c, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 as u32 == BST_CHECKED.0),
        1 => Val::I(cursel()? as i64),
        2 => Val::I(get_text(c).trim().parse::<i64>().ok()?),
        3 => Val::I(SendMessageW(c, TBM_GETPOS_, WPARAM(0), LPARAM(0)).0 as i64),
        4 => Val::S(get_text(c)),
        7 => Val::S(list.get(cursel()?)?.clone()),
        _ => return None,
    })
}

/// Chỉ áp dụng lựa chọn khi danh sách đã đóng (tránh đổi ngôn ngữ / theme lúc đang dò bằng phím).
unsafe fn combo_committed(c: HWND, code: u32) -> bool {
    code == CBN_CLOSEUP || (code == CBN_SELCHANGE && SendMessageW(c, CB_GETDROPPEDSTATE, WPARAM(0), LPARAM(0)).0 == 0)
}

/// Xử lý thông báo từ điều khiển của hàng `base`.
unsafe fn on_control(base: usize, code: u32, is_reset: bool) {
    // Lấy thông tin cần thiết rồi nhả borrow trước khi gọi with_app.
    let job = OPTS.with(|o| {
        let b = o.try_borrow().ok()?;
        let st = b.as_ref()?;
        if st.init || base >= st.rows.len() {
            return None;
        }
        let r = &st.rows[base];
        let (kind, ok, list): (u8, bool, Vec<String>) = match &r.kind {
            Kind::Check => (0, code == BN_CLICKED, vec![]),
            Kind::Combo(_) => (1, combo_committed(st.ctrls[base], code), vec![]),
            Kind::Num(..) => (2, code == EN_CHANGE || code == EN_KILLFOCUS, vec![]),
            Kind::Slider(..) => (3, true, vec![]),
            Kind::Text => (4, code == EN_CHANGE, vec![]),
            Kind::Color => (5, code == BN_CLICKED, vec![]),
            Kind::Font => (7, combo_committed(st.ctrls[base], code), st.fonts.clone()),
        };
        ok.then(|| (r.set, r.get, kind, list, st.ctrls[base], st.hwnd))
    });
    let Some((set, get, kind, list, ctrl, owner)) = job else { return };
    let Some(before) = with_app(|a| a.cfg.clone()) else { return };
    let val = if kind == 5 {
        let new = if is_reset {
            Some(None)
        } else {
            let cur = if let Val::C(c) = get(&before) { c } else { None };
            pick_color(owner, cur).map(Some)
        };
        new.map(Val::C)
    } else if code == EN_KILLFOCUS && kind == 2 {
        // Rời ô số: hiển thị lại giá trị đã được giới hạn.
        if let Val::I(n) = get(&before) {
            set_text(ctrl, &n.to_string());
        }
        return;
    } else {
        read(kind, ctrl, &list)
    };
    let Some(v) = val else { return };
    let mut after = before.clone();
    set(&mut after, v);
    // Giá trị không đổi (đóng danh sách, thanh trượt đứng yên): không dựng lại widget vô ích.
    // Công tắc luôn đi tiếp vì "Khởi động cùng Windows" đã ghi registry trong `set`.
    if kind != 0 && format!("{before:?}") == format!("{after:?}") {
        return;
    }
    let lang = with_app(|a| {
        let old = a.lang();
        a.set_cfg(after.clone());
        (old, a.lang())
    });
    let Some((old_lang, new_lang)) = lang else { return };
    if old_lang != new_lang {
        relabel(new_lang);
    }
    if after.theme != before.theme || after.backdrop != before.backdrop {
        apply_theme(owner, after.theme, after.backdrop);
        OPTS.with(|o| {
            if let Some(st) = o.borrow().as_ref() {
                theme_controls(st);
            }
        });
    }
    refresh(&after, new_lang == Lang::Vi);
}

/// Đóng và mở lại (đổi DPI), giữ vị trí và trang đang xem.
unsafe fn rebuild(hwnd: HWND) {
    let sel = OPTS.with(|o| o.borrow().as_ref().map_or(0, |s| s.sel));
    let mut r = RECT::default();
    let _ = GetWindowRect(hwnd, &mut r);
    let data = with_app(|a| (a.lang(), a.cfg.clone()));
    let _ = DestroyWindow(hwnd);
    if let Some((lang, cfg)) = data {
        open(lang, cfg);
        if let Some(h) = state_hwnd() {
            let _ = SetWindowPos(h, None, r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
            select_page(sel);
        }
    }
}

// ---------- vẽ ----------

/// Tô hình chữ nhật bo góc khử răng cưa (alpha 0..255) lên bộ đệm premultiplied.
fn fill_round(px: &mut [u32], stride: i32, rc: RECT, radius: i32, color: u32, alpha: u32) {
    style::fill_round(px, stride, rc, radius, color, alpha);
}

/// Vẽ chữ bằng GDI vào mặt nạ rồi ghép lên canvas theo kênh alpha (chữ sắc nét trên nền trong suốt).
unsafe fn draw_text(cv: &mut Canvas, font: HFONT, s: &str, rc: RECT, flags: DRAW_TEXT_FORMAT, color: u32, alpha: u32) {
    style::draw_text(cv, font, s, rc, flags, color, alpha);
}

/// Vẽ toàn bộ cửa sổ (thanh tiêu đề tự vẽ, thanh điều hướng, thẻ nội dung) lên một canvas 32-bit
/// premultiplied rồi BitBlt: vùng để alpha 0 sẽ lộ Mica/Acrylic phía sau, chữ có alpha sắc nét.
unsafe fn paint_window(hwnd: HWND) {
    let pal = PAL.with(|p| p.get());
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let (w, h) = (client.right, client.bottom);
    let data = OPTS.with(|o| {
        o.try_borrow().ok()?.as_ref().map(|s| {
            (s.names, s.sel, s.hover, s.cap_hover, s.title.clone(), s.rows.iter().map(|r| r.tab).collect::<Vec<_>>())
        })
    });
    let (Some((names, sel, hover, cap_hover, title, tabs)), Some(mut cv)) = (data, Canvas::new(w, h)) else {
        let _ = EndPaint(hwnd, &ps);
        return;
    };
    style::paint_backdrop(&mut cv, &pal.cols());
    let tint = if pal.dark { 0xFFFFFF } else { 0x000000 };

    let body_y = scale(BODY_Y);
    let pane = RECT { left: scale(NAV_W), top: body_y, right: w - scale(8), bottom: h - scale(8) };

    // Khung nội dung là một thẻ bo góc nổi trên vật liệu nền: chỉ tô đúng phần thẻ (đục), còn các
    // khe và góc bo xung quanh để alpha 0 lộ Mica/Acrylic (khung DWM đã kéo giãn phủ các vùng đó).
    fill_round(cv.px(), w, pane, scale(8), pal.pane, 255);

    // Các thẻ của trang đang chọn.
    let mut yi = [0i32; 7];
    for tab in &tabs {
        let idx = &mut yi[(*tab).min(6)];
        let y = *idx;
        *idx += 1;
        if *tab != sel {
            continue;
        }
        let top = pane.top + scale(ROW_TOP + y * ROW_PITCH);
        let card = RECT { left: pane.left + scale(CARD_X), top, right: pane.left + scale(CARD_X + CARD_W), bottom: top + scale(ROW_H) };
        fill_round(cv.px(), w, card, scale(6), pal.border, 255);
        let inner = RECT { left: card.left + 1, top: card.top + 1, right: card.right - 1, bottom: card.bottom - 1 };
        fill_round(cv.px(), w, inner, (scale(6) - 1).max(1), pal.card, 255);
    }

    let aa = ANTIALIASED_QUALITY.0 as u32;
    let nav_font = mk_font(scale(14), 400, "Segoe UI", aa);
    let nav_icons = mk_font(scale(16), 400, "Segoe MDL2 Assets", aa);

    // Tiêu đề trang (tự vẽ để nằm trực tiếp trên nền Mica/Acrylic, không bị ô đục che).
    let head_rc = RECT { left: pane.left + scale(CARD_X), top: pane.top + scale(12), right: pane.right - scale(CARD_X), bottom: pane.top + scale(12 + 40) };
    draw_text(&mut cv, pal.title, names[sel.min(names.len() - 1)], head_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS, pal.text, 255);

    // Thanh điều hướng: nền trong suốt (lộ Mica/Acrylic), ô chọn và chữ có alpha.
    for (i, name) in names.iter().enumerate() {
        let top = body_y + scale(NAV_TOP + i as i32 * NAV_ITEM_H);
        let item = RECT { left: scale(8), top, right: scale(NAV_W - 8), bottom: top + scale(NAV_ITEM_H - 4) };
        if i == sel || hover == Some(i) {
            let a = if i == sel { if pal.dark { 30 } else { 20 } } else { 12 };
            fill_round(cv.px(), w, item, scale(5), tint, a);
        }
        if i == sel {
            let bar = RECT { left: item.left, top: top + scale(10), right: item.left + scale(3), bottom: item.bottom - scale(10) };
            fill_round(cv.px(), w, bar, (scale(3) / 2).max(1), pal.accent, 255);
        }
        draw_text(&mut cv, nav_icons, ICONS[i], RECT { left: scale(22), ..item }, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, pal.text, 255);
        draw_text(&mut cv, nav_font, name, RECT { left: scale(52), ..item }, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS, pal.text, 255);
    }

    // Thanh tiêu đề tự vẽ: biểu tượng + tên cửa sổ, hai nút thu nhỏ / đóng ở góc phải.
    let active = GetForegroundWindow() == hwnd;
    style::paint_title_bar(&mut cv, w, &pal.cols(), &style::Caption { title: &title, active, hover: cap_hover, font: pal.caption });

    let _ = DeleteObject(nav_font);
    let _ = DeleteObject(nav_icons);
    // Cửa sổ không layered nên control gốc vẫn nằm trên nền tự vẽ. Giữ nguyên kênh alpha: thanh
    // tiêu đề và cột điều hướng trong suốt, khung nội dung (chứa control gốc) được tô đục.
    let _ = BitBlt(dc, 0, 0, w, h, cv.hdc, 0, 0, SRCCOPY);
    let _ = EndPaint(hwnd, &ps);
}

/// Vẽ công tắc bật/tắt (cả hàng) và nút bấm.
unsafe fn custom_draw(cd: &NMCUSTOMDRAW) {
    let pal = PAL.with(|p| p.get());
    let btn = cd.hdr.hwndFrom;
    let (w, h) = (cd.rc.right - cd.rc.left, cd.rc.bottom - cd.rc.top);
    let Some(mut cv) = Canvas::new(w, h) else { return };
    let id = GetDlgCtrlID(btn) as usize;
    let is_toggle = GetWindowLongW(btn, GWL_STYLE) as u32 & 0xF == BS_AUTOCHECKBOX as u32;
    let hot = cd.uItemState.0 & CDIS_HOT.0 != 0;
    let focus = cd.uItemState.0 & CDIS_FOCUS.0 != 0 && cd.uItemState.0 & CDIS_SHOWKEYBOARDCUES.0 != 0;
    let disabled = cd.uItemState.0 & CDIS_DISABLED.0 != 0;
    let fg = if disabled { pal.dim } else { pal.text };
    let tint = if pal.dark { 0xFFFFFF } else { 0x000000 };
    let all = RECT { left: 0, top: 0, right: w, bottom: h };

    cv.px().fill(0xFF00_0000 | pal.card);
    if focus {
        fill_round(cv.px(), w, all, scale(5), pal.text, 255);
        let inner = RECT { left: scale(2), top: scale(2), right: w - scale(2), bottom: h - scale(2) };
        fill_round(cv.px(), w, inner, scale(4), pal.card, 255);
    }
    let mut text = get_text(btn);
    let mut tr = all;
    let mut flags = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    if is_toggle {
        if hot && !disabled {
            fill_round(cv.px(), w, all, scale(5), tint, 8);
        }
        let on = SendMessageW(btn, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 as u32 == BST_CHECKED.0;
        let (tw, th) = (scale(40), scale(20));
        let x = w - scale(11) - tw;
        let y = (h - th) / 2;
        let track = RECT { left: x, top: y, right: x + tw, bottom: y + th };
        let knob = scale(12);
        let kx = if on { x + tw - scale(4) - knob } else { x + scale(4) };
        let kr = RECT { left: kx, top: y + (th - knob) / 2, right: kx + knob, bottom: y + (th - knob) / 2 + knob };
        let fill = if disabled { pal.dim } else if on { pal.accent } else { pal.dim };
        fill_round(cv.px(), w, track, th / 2, fill, 255);
        if !on {
            let inner = RECT { left: x + scale(1), top: y + scale(1), right: x + tw - scale(1), bottom: y + th - scale(1) };
            fill_round(cv.px(), w, inner, th / 2 - scale(1), pal.card, 255);
        }
        let kc = if on { if pal.dark { 0x000000 } else { 0xFFFFFF } } else { fill };
        fill_round(cv.px(), w, kr, knob / 2, kc, 255);
        tr.left = scale(11);
        tr.right = x - scale(10);
        flags |= DT_LEFT | DT_END_ELLIPSIS;
    } else {
        fill_round(cv.px(), w, all, scale(5), if focus { pal.text } else { pal.border }, 255);
        let inner = RECT { left: scale(1), top: scale(1), right: w - scale(1), bottom: h - scale(1) };
        fill_round(cv.px(), w, inner, scale(4), pal.field, 255);
        if hot && !disabled {
            fill_round(cv.px(), w, inner, scale(4), tint, 14);
        }
        flags |= DT_CENTER;
        // Nút màu (id 6000..7000): thêm ô mẫu màu bên trái.
        if (6000..7000).contains(&id) {
            let s = scale(14);
            let sw = RECT { left: scale(10), top: (h - s) / 2, right: scale(10) + s, bottom: (h - s) / 2 + s };
            fill_round(cv.px(), w, sw, scale(3), pal.dim, 255);
            let inner = RECT { left: sw.left + 1, top: sw.top + 1, right: sw.right - 1, bottom: sw.bottom - 1 };
            let color = text.strip_prefix('#').and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(pal.field);
            fill_round(cv.px(), w, inner, scale(2), color, 255);
            tr.left = sw.right;
        }
    }
    let font = SelectObject(cv.hdc, pal.font);
    SetBkMode(cv.hdc, TRANSPARENT);
    SetTextColor(cv.hdc, colorref(fg));
    let mut t: Vec<u16> = std::mem::take(&mut text).encode_utf16().collect();
    DrawTextW(cv.hdc, &mut t, &mut tr, flags);
    SelectObject(cv.hdc, font);
    let _ = GdiFlush();
    for p in cv.px() {
        *p |= 0xFF00_0000;
    }
    let _ = BitBlt(cd.hdc, cd.rc.left, cd.rc.top, w, h, cv.hdc, 0, 0, SRCCOPY);
}

/// Mục điều hướng dưới con trỏ.
fn nav_hit(lp: LPARAM) -> Option<usize> {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32 - scale(BODY_Y + NAV_TOP);
    let i = y / scale(NAV_ITEM_H);
    (x >= 0 && x < scale(NAV_W) && y >= 0 && (i as usize) < TABS_EN.len()).then_some(i as usize)
}

/// Nút thanh tiêu đề (0 = thu nhỏ, 1 = đóng) ứng với mã hit-test của vùng phi khách hàng.
fn cap_from_hit(hit: u32) -> Option<u8> {
    if hit == HTMINBUTTON {
        Some(0)
    } else if hit == HTCLOSE {
        Some(1)
    } else {
        None
    }
}

fn set_cap_hover(hwnd: HWND, h: Option<u8>) {
    let changed = OPTS.with(|o| match o.try_borrow_mut().ok().as_mut().and_then(|b| b.as_mut()) {
        Some(st) if st.cap_hover != h => {
            st.cap_hover = h;
            true
        }
        _ => false,
    });
    if changed {
        unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            rc.bottom = scale(TITLE_H);
            let _ = InvalidateRect(hwnd, Some(&rc), false);
        }
    }
}

fn set_hover(hwnd: HWND, h: Option<usize>) {
    let changed = OPTS.with(|o| match o.try_borrow_mut().ok().as_mut().and_then(|b| b.as_mut()) {
        Some(st) if st.hover != h => {
            st.hover = h;
            true
        }
        _ => false,
    });
    if changed {
        unsafe {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

unsafe extern "system" fn opts_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Bỏ hoàn toàn thanh tiêu đề / viền mặc định: toàn bộ cửa sổ trở thành vùng khách hàng.
        WM_NCCALCSIZE => {
            if wp.0 != 0 {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        // Kích thước cố định (không kéo giãn) nhưng vẫn giữ WS_THICKFRAME để DWM vẽ bóng đổ và bo góc.
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lp.0 as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            let (mw, mh) = (CLIENT_W * dpi / 96, WIN_H * dpi / 96);
            mmi.ptMinTrackSize = POINT { x: mw, y: mh };
            mmi.ptMaxTrackSize = POINT { x: mw, y: mh };
            LRESULT(0)
        }
        // Nút thu nhỏ / đóng nằm ở hai ô bên phải thanh tiêu đề; phần còn lại của thanh tiêu đề
        // trả HTCAPTION để Windows lo kéo cửa sổ, hít cạnh màn hình, nhấp đúp và menu hệ thống.
        WM_NCHITTEST => {
            let sx = (lp.0 & 0xFFFF) as i16 as i32;
            let sy = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            let (x, y) = (sx - rc.left, sy - rc.top);
            let (w, th, bw) = (rc.right - rc.left, scale(TITLE_H), scale(CAP_BTN_W));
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
        // Kích hoạt / ngừng kích hoạt: vẽ lại thanh tiêu đề (chữ và nút mờ đi khi cửa sổ không phải foreground).
        // Trả 1 luôn, KHÔNG gọi DefWindowProc: DefWindowProc sẽ vẽ thanh tiêu đề mặc định (màu xanh)
        // đè lên vùng khách hàng khi cửa sổ có nền Mica/Acrylic kéo giãn toàn khung.
        WM_NCACTIVATE => {
            if wp.0 == 0 {
                set_cap_hover(hwnd, None);
            }
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            rc.bottom = scale(TITLE_H);
            let _ = InvalidateRect(hwnd, Some(&rc), false);
            style::keep_backdrop_active(hwnd)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_window(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            set_hover(hwnd, nav_hit(lp));
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            LRESULT(0)
        }
        WM_MOUSELEAVE_ => {
            set_hover(hwnd, None);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(i) = nav_hit(lp) {
                select_page(i);
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            let pal = PAL.with(|p| p.get());
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let dim = DIM.with(|d| d.borrow().contains(&lp.0));
            // Mọi nhãn tĩnh đều nằm trên thẻ (tiêu đề trang được vẽ trực tiếp trên canvas).
            SetTextColor(hdc, colorref(if dim { pal.dim } else { pal.text }));
            SetBkColor(hdc, colorref(pal.card));
            LRESULT(pal.br_card.0 as isize)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let pal = PAL.with(|p| p.get());
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            SetTextColor(hdc, colorref(pal.text));
            SetBkColor(hdc, colorref(pal.field));
            LRESULT(pal.br_field.0 as isize)
        }
        WM_NOTIFY => {
            let hdr = &*(lp.0 as *const NMHDR);
            if hdr.code == NM_CUSTOMDRAW {
                let mut class = [0u16; 16];
                let n = GetClassNameW(hdr.hwndFrom, &mut class);
                if String::from_utf16_lossy(&class[..n.max(0) as usize]).eq_ignore_ascii_case("button") {
                    let cd = &*(lp.0 as *const NMCUSTOMDRAW);
                    if cd.dwDrawStage == CDDS_PREPAINT {
                        custom_draw(cd);
                        return LRESULT(CDRF_SKIPDEFAULT as isize);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            let code = ((wp.0 >> 16) & 0xFFFF) as u32;
            // IDCANCEL: phím Esc qua IsDialogMessage.
            if id == 2 && lp.0 == 0 {
                let _ = DestroyWindow(hwnd);
            } else if (7000..8000).contains(&id) {
                on_control(id - 7000, code, true);
            } else if (6000..7000).contains(&id) {
                on_control(id - 6000, code, false);
            }
            LRESULT(0)
        }
        WM_HSCROLL => {
            let id = GetDlgCtrlID(HWND(lp.0 as *mut core::ffi::c_void)) as usize;
            if (6000..7000).contains(&id) {
                on_control(id - 6000, 0, false);
            }
            LRESULT(0)
        }
        // Windows đổi sáng/tối hoặc màu nhấn.
        WM_SETTINGCHANGE => {
            if let Some((theme, backdrop)) = with_app(|a| (a.cfg.theme, a.cfg.backdrop)) {
                apply_theme(hwnd, theme, backdrop);
                OPTS.with(|o| {
                    if let Ok(b) = o.try_borrow() {
                        if let Some(st) = b.as_ref() {
                            theme_controls(st);
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let _ = PostMessageW(hwnd, WM_REBUILD, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_REBUILD => {
            rebuild(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let st = OPTS.with(|o| o.borrow_mut().take());
            drop(st);
            DIM.with(|d| d.borrow_mut().clear());
            let p = PAL.with(|p| p.replace(Pal::default()));
            for o in [HGDIOBJ(p.br_bg.0), HGDIOBJ(p.br_card.0), HGDIOBJ(p.br_field.0), HGDIOBJ(p.font.0), HGDIOBJ(p.title.0), HGDIOBJ(p.caption.0)] {
                let _ = DeleteObject(o);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn pick_color(owner: HWND, cur: Option<u32>) -> Option<u32> {
    static mut CUSTOM: [COLORREF; 16] = [COLORREF(0); 16];
    let c = cur.unwrap_or(0xFFFFFF);
    let bgr = ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF);
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(bgr),
        lpCustColors: std::ptr::addr_of_mut!(CUSTOM) as *mut COLORREF,
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    if ChooseColorW(&mut cc).as_bool() {
        let v = cc.rgbResult.0;
        Some(((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF))
    } else {
        None
    }
}
