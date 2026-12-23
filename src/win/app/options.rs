//! Cửa sổ Options nhiều tab. Mỗi thay đổi áp dụng ngay (không cần nút OK).

use super::with_app;
use crate::config::*;
use crate::runcat::{Runner, SpeedSource};
use crate::skin;
use crate::win::util::{self, wide};
use std::cell::RefCell;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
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
    Num,
    Text,
    Color,
    Skin,
}

struct Row {
    tab: usize,
    en: &'static str,
    vi: &'static str,
    kind: Kind,
    get: fn(&Config) -> Val,
    set: fn(&mut Config, Val),
}

macro_rules! chk {
    ($t:expr, $en:expr, $vi:expr, $($f:tt)+) => {
        Row { tab: $t, en: $en, vi: $vi, kind: Kind::Check, get: |c| Val::B(c.$($f)+), set: |c, v| { if let Val::B(b) = v { c.$($f)+ = b } } }
    };
}
macro_rules! num {
    ($t:expr, $en:expr, $vi:expr, $min:expr, $max:expr, $ty:ty, $($f:tt)+) => {
        Row { tab: $t, en: $en, vi: $vi, kind: Kind::Num, get: |c| Val::I(c.$($f)+ as i64), set: |c, v| { if let Val::I(i) = v { c.$($f)+ = i.clamp($min, $max) as $ty } } }
    };
}
macro_rules! txt {
    ($t:expr, $en:expr, $vi:expr, $($f:tt)+) => {
        Row { tab: $t, en: $en, vi: $vi, kind: Kind::Text, get: |c| Val::S(c.$($f)+.clone()), set: |c, v| { if let Val::S(s) = v { c.$($f)+ = s } } }
    };
}
macro_rules! col {
    ($t:expr, $en:expr, $vi:expr, $($f:tt)+) => {
        Row { tab: $t, en: $en, vi: $vi, kind: Kind::Color, get: |c| Val::C(c.$($f)+), set: |c, v| { if let Val::C(x) = v { c.$($f)+ = x } } }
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
        Row { tab: 0, en: "Language", vi: "Ngôn ngữ", kind: Kind::Combo(vec!["Automatic / Tự động", "English", "Tiếng Việt"]),
            get: |c| Val::I(match c.lang { Lang::Auto => 0, Lang::En => 1, Lang::Vi => 2 }),
            set: |c, v| c.lang = match idx(v) { 1 => Lang::En, 2 => Lang::Vi, _ => Lang::Auto } },
        Row { tab: 0, en: "Theme", vi: "Giao diện", kind: Kind::Combo(vec!["Follow Windows", "Light", "Dark"]),
            get: |c| Val::I(match c.theme { Theme::Auto => 0, Theme::Light => 1, Theme::Dark => 2 }),
            set: |c, v| c.theme = match idx(v) { 1 => Theme::Light, 2 => Theme::Dark, _ => Theme::Auto } },
        num!(0, "Update interval (ms)", "Chu kỳ cập nhật (ms)", 200, 60000, u32, interval_ms),
        chk!(0, "Show tooltip on hover", "Hiện tooltip khi rê chuột", show_tooltip),
        Row { tab: 0, en: "Double-click action", vi: "Khi nhấp đúp", kind: Kind::Combo(vec!["Nothing", "Options", "Traffic history", "Task Manager"]),
            get: |c| Val::I(match c.dbl_click { DblClick::None => 0, DblClick::Options => 1, DblClick::History => 2, DblClick::TaskManager => 3 }),
            set: |c, v| c.dbl_click = match idx(v) { 1 => DblClick::Options, 2 => DblClick::History, 3 => DblClick::TaskManager, _ => DblClick::None } },
        Row { tab: 0, en: "Start with Windows", vi: "Khởi động cùng Windows", kind: Kind::Check,
            get: |_| Val::B(util::autostart_enabled()), set: |_, v| { if let Val::B(b) = v { util::set_autostart(b) } } },
        chk!(0, "Tray icon per device", "Icon khay cho từng thiết bị", tray_icons),
        chk!(0, "Low battery notification", "Thông báo pin yếu", low_battery_alert),
        num!(0, "Low battery threshold (%)", "Ngưỡng pin yếu (%)", 1, 90, u8, low_battery),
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
        Row { tab: 2, en: "Speed unit", vi: "Đơn vị tốc độ", kind: Kind::Combo(vec!["Auto", "KB/s", "MB/s"]),
            get: |c| Val::I(match c.speed_unit { SpeedUnit::Auto => 0, SpeedUnit::Kb => 1, SpeedUnit::Mb => 2 }),
            set: |c, v| c.speed_unit = match idx(v) { 1 => SpeedUnit::Kb, 2 => SpeedUnit::Mb, _ => SpeedUnit::Auto } },
        chk!(2, "Short mode (fewer decimals)", "Chế độ gọn (ít số lẻ)", speed_short),
        chk!(2, "Hide unit", "Ẩn đơn vị", hide_unit),
        chk!(2, "Hide percent sign", "Ẩn dấu %", hide_percent),
        chk!(2, "Space between value and unit", "Dấu cách giữa số và đơn vị", sep_space),
        Row { tab: 2, en: "Memory display", vi: "Hiển thị bộ nhớ", kind: Kind::Combo(vec!["Percent", "Used", "Available"]),
            get: |c| Val::I(match c.mem_display { MemDisplay::Percent => 0, MemDisplay::Used => 1, MemDisplay::Available => 2 }),
            set: |c, v| c.mem_display = match idx(v) { 1 => MemDisplay::Used, 2 => MemDisplay::Available, _ => MemDisplay::Percent } },
        txt!(2, "Font name", "Tên font", font_name),
        num!(2, "Font size (px at 100%)", "Cỡ chữ (px ở 100%)", 8, 48, i32, font_size),
        col!(2, "Text color", "Màu chữ", text_color),
        col!(2, "Background color (floating)", "Màu nền (cửa sổ nổi)", back_color),
        // 3: Labels
        txt!(3, "Upload label", "Nhãn tải lên", labels.up),
        txt!(3, "Download label", "Nhãn tải xuống", labels.down),
        txt!(3, "Total speed label", "Nhãn tổng tốc độ", labels.total),
        txt!(3, "CPU label", "Nhãn CPU", labels.cpu),
        txt!(3, "Memory label", "Nhãn RAM", labels.mem),
        txt!(3, "GPU label", "Nhãn GPU", labels.gpu),
        txt!(3, "CPU temperature label", "Nhãn nhiệt độ CPU", labels.cpu_temp),
        txt!(3, "GPU temperature label", "Nhãn nhiệt độ GPU", labels.gpu_temp),
        txt!(3, "Today's traffic label", "Nhãn lưu lượng hôm nay", labels.today),
        txt!(3, "Month's traffic label", "Nhãn lưu lượng tháng", labels.month),
        // 4: Window
        Row { tab: 4, en: "Show on", vi: "Hiển thị trên", kind: Kind::Combo(vec!["Taskbar", "Floating window"]),
            get: |c| Val::I(if c.mode == Mode::Taskbar { 0 } else { 1 }),
            set: |c, v| c.mode = if idx(v) == 0 { Mode::Taskbar } else { Mode::Floating } },
        chk!(4, "Taskbar: place at the left edge", "Taskbar: đặt ở mép trái", tbar_left),
        Row { tab: 4, en: "Rows", vi: "Số hàng", kind: Kind::Combo(vec!["1 row", "2 rows"]),
            get: |c| Val::I(c.rows.clamp(1, 2) as i64 - 1), set: |c, v| c.rows = idx(v) as u8 + 1 },
        num!(4, "Item spacing (px)", "Khoảng cách giữa mục (px)", 0, 60, i32, item_space),
        chk!(4, "Hide when an app is fullscreen", "Ẩn khi có ứng dụng toàn màn hình", hide_fullscreen),
        num!(4, "Floating opacity (20-255)", "Độ đục cửa sổ nổi (20-255)", 20, 255, u8, opacity),
        chk!(4, "Floating: always on top", "Cửa sổ nổi: luôn ở trên", always_on_top),
        chk!(4, "Floating: lock position", "Cửa sổ nổi: khóa vị trí", lock_pos),
        chk!(4, "Floating: mouse click-through", "Cửa sổ nổi: chuột xuyên qua", mouse_penetrate),
        Row { tab: 4, en: "Floating skin (TrafficMonitor)", vi: "Skin cửa sổ nổi (TrafficMonitor)", kind: Kind::Skin,
            get: |c| Val::S(c.skin.clone().unwrap_or_default()),
            set: |c, v| {
                if let Val::S(s) = v {
                    if s.is_empty() {
                        c.skin = None;
                    } else {
                        c.skin = Some(s);
                        c.mode = Mode::Floating; // skin chỉ hiển thị ở cửa sổ nổi
                    }
                }
            } },
        chk!(4, "Skin: compact layout", "Skin: bố cục nhỏ gọn", skin_small),
        // 5: Alerts
        chk!(5, "Warn when today's traffic exceeds", "Cảnh báo khi lưu lượng hôm nay vượt", traffic_tip),
        num!(5, "   limit (MB)", "   mức (MB)", 1, 10_000_000, u32, traffic_tip_mb),
        chk!(5, "Warn when memory usage exceeds", "Cảnh báo khi RAM vượt", mem_tip),
        num!(5, "   limit (%)", "   mức (%)", 10, 99, u8, mem_tip_pct),
        // 6: RunCat 365
        chk!(6, "Show animated runner on widget", "Hiện nhân vật chạy trên widget", runcat_widget),
        chk!(6, "Animate system tray icon", "Chạy icon RunCat ở khay hệ thống", runcat_tray),
        Row {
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
        Row {
            tab: 6,
            en: "Animation speed follows",
            vi: "Tốc độ chạy theo",
            kind: Kind::Combo(vec!["CPU", "Memory (RAM)", "GPU", "Network"]),
            get: |c| Val::I(c.runcat_source.index() as i64),
            set: |c, v| c.runcat_source = SpeedSource::from_index(idx(v)),
        },
        Row {
            tab: 6,
            en: "FPS max limit",
            vi: "Giới hạn FPS tối đa",
            kind: Kind::Combo(vec!["Unlimited (40 FPS)", "30 FPS", "20 FPS", "10 FPS"]),
            get: |c| Val::I(match c.runcat_fps_limit { 30 => 1, 20 => 2, 10 => 3, _ => 0 }),
            set: |c, v| c.runcat_fps_limit = match idx(v) { 1 => 30, 2 => 20, 3 => 10, _ => 0 },
        },
    ]
}

struct State {
    hwnd: HWND,
    tab: HWND,
    pages: Vec<HWND>,
    rows: Vec<Row>,
    ctrls: Vec<HWND>,
    skins: Vec<String>,
    font: HFONT,
    init: bool,
}

thread_local! {
    static OPTS: RefCell<Option<State>> = const { RefCell::new(None) };
}

unsafe fn mk_ui_font(dpi: i32) -> HFONT {
    let f = wide("Segoe UI");
    let px = -(14 * dpi / 96).max(12);
    CreateFontW(
        px,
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
        CLEARTYPE_QUALITY.0 as u32,
        DEFAULT_PITCH.0 as u32,
        PCWSTR(f.as_ptr()),
    )
}

unsafe fn mk(class: PCWSTR, text: &str, style: WINDOW_STYLE, x: i32, y: i32, w: i32, h: i32, parent: HWND, id: usize, font: HFONT) -> HWND {
    let t = wide(text);
    let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        PCWSTR(t.as_ptr()),
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as *mut core::ffi::c_void),
        hinst,
        None,
    )
    .unwrap_or_default();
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

pub fn open(lang: Lang, cfg: Config, root: std::path::PathBuf) {
    let already = OPTS.with(|o| o.borrow().as_ref().map(|s| s.hwnd));
    if let Some(h) = already {
        unsafe {
            if IsWindow(h).as_bool() {
                let _ = SetForegroundWindow(h);
                return;
            }
        }
    }
    let vi = lang == Lang::Vi;
    let rows = rows();
    let mut skins: Vec<String> = skin::list(&root).iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
    skins.sort();

    unsafe {
        let icc = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_TAB_CLASSES | ICC_WIN95_CLASSES };
        let _ = InitCommonControlsEx(&icc);
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cls = WNDCLASSW {
            lpfnWndProc: Some(opts_proc),
            hInstance: hinst,
            lpszClassName: w!("TrafficBatteryOpts"),
            hIcon: super::app_icon(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as isize as *mut core::ffi::c_void),
            ..Default::default()
        };
        RegisterClassW(&cls);
        let page_cls = WNDCLASSW {
            lpfnWndProc: Some(page_proc),
            hInstance: hinst,
            lpszClassName: w!("TrafficBatteryPage"),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as isize as *mut core::ffi::c_void),
            ..Default::default()
        };
        RegisterClassW(&page_cls);

        let title = wide(crate::i18n::tr(lang, crate::i18n::Key::Options).trim_end_matches('…'));
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("TrafficBatteryOpts"),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            680,
            660,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let sc = |v: i32| v * dpi / 96;
        let _ = SetWindowPos(hwnd, None, 0, 0, sc(680), sc(660), SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        let dark_val: i32 = if !util::system_is_light(true) { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark_val as *const _ as *const core::ffi::c_void, std::mem::size_of::<i32>() as u32);
        let font = mk_ui_font(dpi);

        let tab = mk(WC_TABCONTROLW, "", WS_CLIPSIBLINGS | WS_TABSTOP, sc(12), sc(12), sc(640), sc(598), hwnd, 1, font);
        let names = if vi { TABS_VI } else { TABS_EN };
        for (i, n) in names.iter().enumerate() {
            let mut t = wide(n);
            let item = TCITEMW { mask: TCIF_TEXT, pszText: PWSTR(t.as_mut_ptr()), ..Default::default() };
            SendMessageW(tab, TCM_INSERTITEMW, WPARAM(i), LPARAM(&item as *const _ as isize));
        }
        let pages: Vec<HWND> = (0..names.len())
            .map(|i| {
                let h = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("TrafficBatteryPage"),
                    PCWSTR::null(),
                    WS_CHILD | WS_CLIPCHILDREN | if i == 0 { WS_VISIBLE } else { WINDOW_STYLE(0) },
                    sc(22),
                    sc(48),
                    sc(620),
                    sc(550),
                    hwnd,
                    None,
                    hinst,
                    None,
                )
                .unwrap_or_default();
                h
            })
            .collect();

        let mut ctrls = Vec::with_capacity(rows.len());
        let mut y_by_tab = vec![sc(16); names.len()];
        for (i, r) in rows.iter().enumerate() {
            let page = pages[r.tab];
            let y = y_by_tab[r.tab];
            y_by_tab[r.tab] += sc(34);
            let label = if vi { r.vi } else { r.en };
            let id = 6000 + i;
            let c = match &r.kind {
                Kind::Check => mk(w!("BUTTON"), label, WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32), sc(16), y, sc(570), sc(24), page, id, font),
                kind => {
                    mk(w!("STATIC"), label, WINDOW_STYLE(0), sc(16), y + sc(4), sc(260), sc(22), page, 0, font);
                    match kind {
                        Kind::Combo(_) | Kind::Skin => mk(w!("COMBOBOX"), "", WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32), sc(286), y, sc(304), sc(240), page, id, font),
                        Kind::Num | Kind::Text => mk(w!("EDIT"), "", WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32), sc(286), y, sc(304), sc(24), page, id, font),
                        Kind::Color => {
                            mk(w!("BUTTON"), "", WS_TABSTOP, sc(286), y, sc(200), sc(24), page, id, font);
                            mk(w!("BUTTON"), if vi { "Mặc định" } else { "Default" }, WS_TABSTOP, sc(494), y, sc(96), sc(24), page, 7000 + i, font)
                        }
                        Kind::Check => unreachable!(),
                    }
                }
            };
            ctrls.push(c);
        }
        // Giá trị ban đầu.
        for (i, r) in rows.iter().enumerate() {
            let c = ctrls[i];
            match (&r.kind, (r.get)(&cfg)) {
                (Kind::Check, Val::B(b)) => {
                    SendMessageW(c, BM_SETCHECK, WPARAM(if b { BST_CHECKED.0 as usize } else { 0 }), LPARAM(0));
                }
                (Kind::Combo(items), v) => {
                    for it in items {
                        let t = wide(it);
                        SendMessageW(c, CB_ADDSTRING, WPARAM(0), LPARAM(t.as_ptr() as isize));
                    }
                    SendMessageW(c, CB_SETCURSEL, WPARAM(idx(v)), LPARAM(0));
                }
                (Kind::Skin, Val::S(cur)) => {
                    let t = wide(if vi { "(Tích hợp sẵn)" } else { "(Built-in)" });
                    SendMessageW(c, CB_ADDSTRING, WPARAM(0), LPARAM(t.as_ptr() as isize));
                    for sname in &skins {
                        let t = wide(sname);
                        SendMessageW(c, CB_ADDSTRING, WPARAM(0), LPARAM(t.as_ptr() as isize));
                    }
                    let sel = skins.iter().position(|x| *x == cur).map_or(0, |p| p + 1);
                    SendMessageW(c, CB_SETCURSEL, WPARAM(sel), LPARAM(0));
                }
                (Kind::Num, Val::I(n)) => set_text(c, &n.to_string()),
                (Kind::Text, Val::S(s)) => set_text(c, &s),
                (Kind::Color, Val::C(col)) => set_text(c, &color_text(col, vi)),
                _ => {}
            }
        }
        OPTS.with(|o| *o.borrow_mut() = Some(State { hwnd, tab, pages, rows, ctrls, skins, font, init: false }));
    }
}

/// Đọc giá trị hiện tại của điều khiển `i` (None nếu chưa hợp lệ, vd ô số đang trống).
unsafe fn read(st: &State, i: usize) -> Option<Val> {
    let c = st.ctrls[i];
    Some(match &st.rows[i].kind {
        Kind::Check => Val::B(SendMessageW(c, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 as u32 == BST_CHECKED.0),
        Kind::Combo(_) => {
            let sel = SendMessageW(c, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
            if sel < 0 {
                return None;
            }
            Val::I(sel as i64)
        }
        Kind::Skin => {
            let sel = SendMessageW(c, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
            if sel <= 0 {
                Val::S(String::new())
            } else {
                Val::S(st.skins.get(sel as usize - 1)?.clone())
            }
        }
        Kind::Num => Val::I(get_text(c).trim().parse::<i64>().ok()?),
        Kind::Text => Val::S(get_text(c)),
        Kind::Color => return None,
    })
}

fn apply(row_set: fn(&mut Config, Val), v: Val) {
    with_app(|a| {
        let mut c = a.cfg.clone();
        row_set(&mut c, v);
        a.set_cfg(c);
    });
}

unsafe extern "system" fn page_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            if let Ok(parent) = GetParent(hwnd) {
                return SendMessageW(parent, WM_COMMAND, wp, lp);
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            SetBkMode(HDC(wp.0 as *mut core::ffi::c_void), TRANSPARENT);
            LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn opts_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NOTIFY => {
            let hdr = &*(lp.0 as *const NMHDR);
            if hdr.code == TCN_SELCHANGE as u32 {
                OPTS.with(|o| {
                    if let Some(st) = o.borrow().as_ref() {
                        let sel = SendMessageW(st.tab, TCM_GETCURSEL, WPARAM(0), LPARAM(0)).0 as usize;
                        for (i, p) in st.pages.iter().enumerate() {
                            let _ = ShowWindow(*p, if i == sel { SW_SHOW } else { SW_HIDE });
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            let code = ((wp.0 >> 16) & 0xFFFF) as u32;
            let (base, is_reset) = if id >= 7000 { (id - 7000, true) } else if id >= 6000 { (id - 6000, false) } else { return LRESULT(0) };
            // Lấy thông tin cần thiết rồi nhả borrow trước khi gọi with_app.
            let job = OPTS.with(|o| {
                let b = o.borrow();
                let st = b.as_ref()?;
                if st.init || base >= st.rows.len() {
                    return None;
                }
                let r = &st.rows[base];
                let ok = match (&r.kind, is_reset) {
                    (Kind::Check, false) => code == 0,
                    (Kind::Combo(_) | Kind::Skin, false) => code == 1,
                    (Kind::Num | Kind::Text, false) => code == 0x0300,
                    (Kind::Color, _) => code == 0,
                    _ => false,
                };
                if !ok {
                    return None;
                }
                let val = if matches!(r.kind, Kind::Color) { None } else { unsafe { read(st, base) } };
                Some((r.set, r.get, matches!(r.kind, Kind::Color), val, st.ctrls[base], st.hwnd))
            });
            let Some((set, get, is_color, val, ctrl, owner)) = job else { return LRESULT(0) };
            if is_color {
                let vi = with_app(|a| a.lang() == Lang::Vi).unwrap_or(false);
                let new = if is_reset {
                    Some(None)
                } else {
                    let cur = with_app(|a| if let Val::C(c) = get(&a.cfg) { c } else { None }).flatten();
                    pick_color(owner, cur).map(Some)
                };
                if let Some(c) = new {
                    apply(set, Val::C(c));
                    set_text(ctrl, &color_text(c, vi));
                }
            } else if let Some(v) = val {
                apply(set, v);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            OPTS.with(|o| {
                if let Some(st) = o.borrow_mut().take() {
                    let _ = DeleteObject(st.font);
                }
            });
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
