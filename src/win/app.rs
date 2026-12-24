//! Ứng dụng Win32: cửa sổ điều khiển ẩn (timer, khay, menu), widget taskbar / cửa sổ nổi.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_HOVER, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::gdi::{self, Bg, Layout, RunnerSource};
use super::hw::{self, DriveInfo, Hw};
use super::util::{self, wide};
use crate::battery_hist::BatteryHistory;
use crate::config::{Config, DblClick, Lang, Mode, Theme};
use crate::i18n::{self, tr, Key};
use crate::drivers;
use crate::fmt;
use crate::layout::{self, Palette, Seg, Traffic};
use crate::model::{AlertTracker, DeviceStatus, Shown, Store};
use crate::runcat::{self, CustomRunner, Runner, SpeedSource};
use crate::traffic::{History, Sample, Sampler};

const WM_APP_BATTERY: u32 = WM_APP + 1;
const WM_APP_TRAY: u32 = WM_APP + 2;
const WM_APP_MENU: u32 = WM_APP + 3;

const TIMER_TICK: usize = 1;
const TIMER_BALLOON: usize = 2;
const TIMER_DEVCHANGE: usize = 3;
const TIMER_RUNCAT: usize = 4;

const BALLOON_ID: u32 = 1000;
const MAIN_ICON_ID: u32 = 2000;
const TRAY_ID_BASE: u32 = 1;

const CTL_CLASS: PCWSTR = w!("TrafficBatteryCtl");
const WIDGET_CLASS: PCWSTR = w!("TrafficBatteryWidget");

static CTL: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static LOCK_POS: AtomicBool = AtomicBool::new(false);
static PENETRATE: AtomicBool = AtomicBool::new(false);
const WM_APP_DBLCLK: u32 = WM_APP + 4;

mod history;
mod menu;
mod options;
pub(super) mod style;

type BatteryBox = Arc<Mutex<Option<Vec<DeviceStatus>>>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WidgetMode {
    Taskbar,
    Floating,
}

struct App {
    cfg: Config,
    dir: PathBuf,
    ctl: HWND,
    widget: Option<HWND>,
    widget_mode: WidgetMode,
    store: Store,
    alerts: AlertTracker,
    sampler: Sampler,
    sample: Sample,
    history: History,
    today: String,
    ticks: u32,
    item_w: Vec<i32>,
    tray: HashMap<String, u32>,
    next_tray: u32,
    balloon_active: bool,
    inbox: BatteryBox,
    refresh_tx: mpsc::Sender<bool>,
    bh: BatteryHistory,
    hw: Hw,
    cpu_temp: Option<f32>,
    gpu_temp: Option<f32>,
    tip: Option<HWND>,
    hist_wnd: Option<HWND>,
    hidden: bool,
    taskbar_failed: bool,
    main_icon: bool,
    ulw_logged: bool,
    traffic_tip_day: String,
    mem_tip_armed: bool,
    runcat_frame: usize,
    runcat_interval: u32,
    custom_runners: Vec<CustomRunner>,
    drives: Vec<DriveInfo>,
}

fn log(dir: &std::path::Path, msg: &str) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")) {
        let _ = writeln!(f, "[{} ms] {}", util::tick(), msg);
    }
}

/// Icon ứng dụng nhúng trong exe (resource id 1); không có thì dùng icon mặc định.
pub(super) fn app_icon() -> HICON {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        LoadIconW(hinst, PCWSTR(1usize as *const u16)).or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default()
    }
}

fn ctl_hwnd() -> HWND {
    HWND(CTL.load(Ordering::Relaxed) as *mut core::ffi::c_void)
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Chạy `f` nếu App sẵn sàng và không bị mượn (tránh tái nhập khi vòng lặp menu).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub(super) fn save_endless_best(best: u32) {
    with_app(|a| {
        if best > a.cfg.endless_high_score {
            a.cfg.endless_high_score = best;
            a.cfg.save(&a.dir);
        }
    });
}

fn copy_wstr<const N: usize>(dst: &mut [u16; N], s: &str) {
    let mut i = 0;
    for c in s.encode_utf16() {
        if i >= N - 1 {
            break;
        }
        dst[i] = c;
        i += 1;
    }
    dst[i] = 0;
}

fn nid(hwnd: HWND, id: u32) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: id,
        ..Default::default()
    }
}

impl App {
    fn lang(&self) -> Lang {
        let id = unsafe { GetUserDefaultUILanguage() };
        i18n::resolve(self.cfg.lang, (id & 0x3FF) == 0x2A)
    }

    // ---------- theme ----------
    fn is_dark(&self, taskbar: bool) -> bool {
        match self.cfg.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => !util::system_is_light(!taskbar),
        }
    }

    // ---------- vòng lặp 1 giây ----------
    fn tick(&mut self) {
        self.sample = self.sampler.sample(self.cfg.adapter.as_deref());
        if self.cfg.show_gpu {
            self.sample.gpu = self.hw.gpu_usage();
        }
        if self.cfg.show_temp {
            if self.ticks % 5 == 0 {
                self.cpu_temp = self.sampler.cpu_temp();
                self.gpu_temp = self.hw.gpu_temp();
            }
            self.sample.cpu_temp = self.cpu_temp;
            self.sample.gpu_temp = self.gpu_temp;
        }
        if self.ticks % 10 == 0 {
            self.drives = hw::storage_info();
        }
        self.today = util::local_date();
        self.history.add(&self.today, self.sample.rx_delta, self.sample.tx_delta);
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks % 60 == 0 {
            self.history.save(&self.dir);
        }
        self.check_tips();
        self.sync_runcat_timer();
        self.ensure_widget();
        let fs = self.cfg.hide_fullscreen && hw::fullscreen_active();
        if fs != self.hidden {
            self.hidden = fs;
            if let Some(w) = self.widget {
                unsafe {
                    let _ = ShowWindow(w, if fs { SW_HIDE } else { SW_SHOWNA });
                }
            }
        }
        self.redraw();
    }

    fn runcat_load_pct(&self) -> f32 {
        match self.cfg.runcat_source {
            SpeedSource::Cpu => self.sample.cpu,
            SpeedSource::Memory => self.sample.mem_pct,
            SpeedSource::Gpu => self.sample.gpu.unwrap_or(self.sample.cpu),
            SpeedSource::Network => runcat::network_load_pct(self.sample.up_bps + self.sample.down_bps),
        }
    }

    fn runcat_interval_ms(&self) -> u32 {
        runcat::frame_interval_ms_capped(self.runcat_load_pct(), self.cfg.runcat_fps_limit)
    }

    fn active_custom_runner(&self) -> Option<&CustomRunner> {
        let name = self.cfg.runcat_custom.as_deref()?;
        self.custom_runners.iter().find(|r| r.name == name)
    }

    fn runcat_source_frame(&self) -> RunnerSource<'_> {
        resolve_runner_source(&self.cfg, &self.custom_runners, self.runcat_frame)
    }

    fn sync_runcat_timer(&mut self) {
        let active = self.cfg.runcat_widget || self.cfg.runcat_tray;
        unsafe {
            if !active {
                if self.runcat_interval != 0 {
                    let _ = KillTimer(self.ctl, TIMER_RUNCAT);
                    self.runcat_interval = 0;
                }
                return;
            }
            let want = self.runcat_interval_ms();
            if self.runcat_interval == 0 || (want as i32 - self.runcat_interval as i32).abs() >= 10 {
                SetTimer(self.ctl, TIMER_RUNCAT, want, None);
                self.runcat_interval = want;
            }
        }
    }

    fn on_runcat_tick(&mut self) {
        self.runcat_frame = self.runcat_frame.wrapping_add(1);
        if self.cfg.runcat_tray {
            self.update_main_icon();
        }
        if self.cfg.runcat_widget && !self.hidden {
            self.redraw();
        }
    }

    /// Cảnh báo lưu lượng hôm nay / RAM vượt ngưỡng (một lần cho mỗi lần vượt).
    fn check_tips(&mut self) {
        let lang = self.lang();
        if self.cfg.traffic_tip && self.traffic_tip_day != self.today {
            let (r, t) = self.history.day(&self.today);
            if r + t >= self.cfg.traffic_tip_mb as u64 * 1024 * 1024 {
                self.traffic_tip_day = self.today.clone();
                self.balloon(tr(lang, Key::TrafficTipTitle), &format!("{}: {}", tr(lang, Key::Today), fmt::bytes(r + t)));
            }
        }
        if self.cfg.mem_tip {
            let p = self.sample.mem_pct;
            if self.mem_tip_armed && p >= self.cfg.mem_tip_pct as f32 {
                self.mem_tip_armed = false;
                self.balloon(tr(lang, Key::MemTipTitle), &format!("RAM {:.0}%", p));
            } else if p < self.cfg.mem_tip_pct as f32 - 5.0 {
                self.mem_tip_armed = true;
            }
        }
    }

    /// `manual`: người dùng bấm làm mới (đọc ngay); tự động thì worker giãn cách tối thiểu 20 giây.
    fn request_refresh(&self, manual: bool) {
        let _ = self.refresh_tx.send(manual);
    }

    fn on_battery(&mut self) {
        let polled = self.inbox.lock().ok().and_then(|mut g| g.take());
        if let Some(v) = polled {
            self.store.merge(v, Instant::now());
        }
        let shown = self.store.shown();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        for d in shown.iter().filter(|d| !d.stale) {
            if let Some(p) = d.percent {
                self.bh.push(&d.key, now, p, d.charging);
            }
        }
        self.bh.save(&self.dir);
        if self.cfg.low_battery_alert {
            let title = tr(self.lang(), Key::LowBatteryTitle);
            for (name, p) in self.alerts.check(&shown, self.cfg.low_battery) {
                self.balloon(title, &format!("{name}: {p}%"));
            }
        }
        self.sync_tray();
        self.redraw();
    }

    // ---------- widget ----------
    fn taskbar_parts() -> Option<(HWND, HWND)> {
        unsafe {
            let tray = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok()?;
            let notify = FindWindowExW(tray, None, w!("TrayNotifyWnd"), PCWSTR::null()).ok()?;
            let (mut pr, mut nr) = (RECT::default(), RECT::default());
            GetWindowRect(tray, &mut pr).ok()?;
            GetWindowRect(notify, &mut nr).ok()?;
            // Taskbar dọc: không nhúng, dùng cửa sổ nổi.
            if (pr.right - pr.left) < (pr.bottom - pr.top) {
                return None;
            }
            Some((tray, notify))
        }
    }

    fn effective_mode(&self) -> WidgetMode {
        if self.cfg.mode == Mode::Taskbar && !self.taskbar_failed && Self::taskbar_parts().is_some() {
            WidgetMode::Taskbar
        } else {
            WidgetMode::Floating
        }
    }

    fn destroy_widget(&mut self) {
        if let Some(t) = self.tip.take() {
            unsafe {
                let _ = DestroyWindow(t);
            }
        }
        if let Some(w) = self.widget.take() {
            unsafe {
                let _ = DestroyWindow(w);
            }
        }
        self.item_w.clear();
    }

    fn ensure_widget(&mut self) {
        let want = self.effective_mode();
        if let Some(w) = self.widget {
            unsafe {
                let alive = IsWindow(w).as_bool();
                let parent_ok = match want {
                    WidgetMode::Taskbar => Self::taskbar_parts().map_or(false, |(t, _)| GetParent(w).ok() == Some(t)),
                    WidgetMode::Floating => GetParent(w).is_err() || GetParent(w).ok().map_or(true, |p| p.0.is_null()),
                };
                if alive && self.widget_mode == want && parent_ok {
                    return;
                }
            }
            self.destroy_widget();
        }
        self.create_widget(want);
    }

    fn create_widget(&mut self, mode: WidgetMode) {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let hwnd = match mode {
                WidgetMode::Taskbar => {
                    let Some((tray, _)) = Self::taskbar_parts() else { return };
                    CreateWindowExW(
                        WS_EX_LAYERED | WS_EX_NOACTIVATE,
                        WIDGET_CLASS,
                        w!("TrafficBattery"),
                        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                        0,
                        0,
                        1,
                        1,
                        tray,
                        None,
                        hinst,
                        None,
                    )
                }
                WidgetMode::Floating => CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | if self.cfg.always_on_top { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) } | if self.cfg.mouse_penetrate { WS_EX_TRANSPARENT } else { WINDOW_EX_STYLE(0) },
                    WIDGET_CLASS,
                    w!("TrafficBattery"),
                    WS_POPUP | WS_VISIBLE,
                    self.cfg.float_x,
                    self.cfg.float_y,
                    1,
                    1,
                    None,
                    None,
                    hinst,
                    None,
                ),
            };
            let hwnd = match hwnd {
                Ok(h) => h,
                Err(e) => {
                    let kind = if mode == WidgetMode::Taskbar { "taskbar child" } else { "floating" };
                    log(&self.dir, &format!("CreateWindowExW({kind}) failed: {e}"));
                    if mode == WidgetMode::Taskbar {
                        // Không nhúng được vào taskbar: dùng cửa sổ nổi để luôn có giao diện.
                        self.taskbar_failed = true;
                        self.create_widget(WidgetMode::Floating);
                    }
                    return;
                }
            };
            if mode == WidgetMode::Taskbar {
                let _ = SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            log(&self.dir, &format!("widget created ({})", if mode == WidgetMode::Taskbar { "taskbar" } else { "floating" }));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, if mode == WidgetMode::Floating { 1 } else { 0 });
            self.widget = Some(hwnd);
            self.widget_mode = mode;
            self.hidden = false;
            self.create_tip(hwnd, hinst);
        }
    }

    fn create_tip(&mut self, widget: HWND, hinst: HMODULE) {
        unsafe {
            let icc = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_WIN95_CLASSES };
            let _ = InitCommonControlsEx(&icc);
            let Ok(tip) = CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                PCWSTR::null(),
                WINDOW_STYLE(TTS_NOPREFIX | TTS_ALWAYSTIP) | WS_POPUP,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                None,
                None,
                hinst,
                None,
            ) else {
                return;
            };
            let mut empty = [0u16; 1];
            let ti = TTTOOLINFOW {
                cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_TRACK | TTF_ABSOLUTE,
                hwnd: widget,
                uId: 1,
                lpszText: PWSTR(empty.as_mut_ptr()),
                ..Default::default()
            };
            SendMessageW(tip, TTM_ADDTOOLW, WPARAM(0), LPARAM(&ti as *const _ as isize));
            SendMessageW(tip, TTM_SETMAXTIPWIDTH, WPARAM(0), LPARAM(520));
            self.tip = Some(tip);
        }
    }

    fn tip_text(&self) -> String {
        let lang = self.lang();
        let mut lines: Vec<String> = self.store.shown().iter().map(|d| layout::tray_tip(d, lang, self.bh.hours_left(&d.key))).collect();
        let (dr, dt) = self.history.day(&self.today);
        let (mr, mt) = self.history.sum_prefix(&self.today[..self.today.len().min(7)]);
        lines.push(format!("{}: ↓ {}  ↑ {}", tr(lang, Key::Today), fmt::bytes(dr), fmt::bytes(dt)));
        lines.push(format!("{}: ↓ {}  ↑ {}", tr(lang, Key::Month), fmt::bytes(mr), fmt::bytes(mt)));
        let mut hw = Vec::new();
        if let Some(g) = self.sample.gpu {
            hw.push(format!("GPU {:.0}%", g));
        }
        if let Some(t) = self.cpu_temp {
            hw.push(format!("CPU {:.0}°C", t));
        }
        if let Some(t) = self.gpu_temp {
            hw.push(format!("GPU {:.0}°C", t));
        }
        if !hw.is_empty() {
            lines.push(hw.join("  ·  "));
        }
        for d in &self.drives {
            let pct = (d.used as f64 / d.total.max(1) as f64) * 100.0;
            lines.push(format!("{}  {} / {} ({:.0}%)", d.name, fmt::bytes(d.used), fmt::bytes(d.total), pct));
        }
        lines.join("\n")
    }

    fn show_tip(&mut self) {
        if !self.cfg.show_tooltip {
            return;
        }
        let (Some(tip), Some(w)) = (self.tip, self.widget) else { return };
        let mut text = wide(&self.tip_text());
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_TRACK | TTF_ABSOLUTE,
            hwnd: w,
            uId: 1,
            lpszText: PWSTR(text.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            SendMessageW(tip, TTM_UPDATETIPTEXTW, WPARAM(0), LPARAM(&ti as *const _ as isize));
            let sz = SendMessageW(tip, TTM_GETBUBBLESIZE, WPARAM(0), LPARAM(&ti as *const _ as isize)).0 as u32;
            let h = (sz >> 16) as i32;
            let mut r = RECT::default();
            let _ = GetWindowRect(w, &mut r);
            let x = r.left.max(0);
            let mut y = r.top - h - 6;
            if y < 0 {
                y = r.bottom + 6;
            }
            let pos = ((y as u32 & 0xFFFF) << 16) | (x as u32 & 0xFFFF);
            SendMessageW(tip, TTM_TRACKPOSITION, WPARAM(0), LPARAM(pos as isize));
            SendMessageW(tip, TTM_TRACKACTIVATE, WPARAM(1), LPARAM(&ti as *const _ as isize));
        }
    }

    fn hide_tip(&mut self) {
        let (Some(tip), Some(w)) = (self.tip, self.widget) else { return };
        let ti = TTTOOLINFOW { cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32, hwnd: w, uId: 1, ..Default::default() };
        unsafe {
            SendMessageW(tip, TTM_TRACKACTIVATE, WPARAM(0), LPARAM(&ti as *const _ as isize));
        }
    }

    fn traffic(&self) -> Traffic {
        let ym = &self.today[..self.today.len().min(7)];
        let (su, st) = self.drives.first().map_or((0, 0), |d| (d.used, d.total));
        Traffic {
            today: self.history.day(&self.today),
            month: self.history.sum_prefix(ym),
            storage_used: su,
            storage_total: st,
        }
    }

    fn redraw(&mut self) {
        let Some(hw) = self.widget else { return };
        let mode = self.widget_mode;
        let pal = Palette::with_cfg(self.is_dark(mode == WidgetMode::Taskbar), &self.cfg);
        let shown = self.store.shown();
        let traffic = self.traffic();
        let lang = self.lang();
        unsafe {
            let dpi_src = if mode == WidgetMode::Taskbar { GetParent(hw).unwrap_or(hw) } else { hw };
            let dpi = GetDpiForWindow(dpi_src).max(96) as i32;
            let scale = |v: i32| v * dpi / 96;
            let rows = self.cfg.rows.clamp(1, 2);

            let mut taskbar_rects = None;
            let items = layout::items(&self.cfg, &self.sample, &traffic, &shown, &pal, self.cfg.low_battery, lang);
            let segs: Vec<Vec<Seg>> = items.iter().map(|i| i.segs.clone()).collect();
            let bars: Vec<Option<f32>> = items.iter().map(|i| i.bar).collect();
            let mut font_px = scale(self.cfg.font_size.clamp(8, 48));
            let height = match mode {
                WidgetMode::Taskbar => {
                    let Some((tray, notify)) = Self::taskbar_parts() else { return };
                    let (mut pr, mut nr) = (RECT::default(), RECT::default());
                    let _ = GetWindowRect(tray, &mut pr);
                    let _ = GetWindowRect(notify, &mut nr);
                    taskbar_rects = Some((pr, nr));
                    pr.bottom - pr.top
                }
                WidgetMode::Floating => rows as i32 * (font_px + scale(10)) + scale(6),
            };
            if rows == 2 {
                font_px = font_px.min(height / 2 - 2);
            }
            let bg = (mode == WidgetMode::Floating).then_some(Bg {
                color: pal.bg,
                alpha: 0xFF,
                border: Some(pal.border),
                radius: scale(10),
            });
            let font_name = self.cfg.font_name.clone();
            let runner = self.cfg.runcat_widget.then(|| gdi::RunnerFrame {
                source: resolve_runner_source(&self.cfg, &self.custom_runners, self.runcat_frame),
                frame_idx: self.runcat_frame,
                color: pal.text,
            });
            let Some(canvas) = gdi::render(Layout {
                items: &segs,
                bars: &bars,
                bar_color: pal.charge,
                rows,
                font_name: &font_name,
                font_px,
                height,
                pad_x: scale(if mode == WidgetMode::Floating { 10 } else { 8 }),
                gap: scale(self.cfg.item_space.clamp(0, 60)),
                bg,
                min_widths: &mut self.item_w,
                straight_alpha: false,
                fixed_width: None,
                runner,
            }) else {
                return;
            };

            let size = SIZE { cx: canvas.w, cy: canvas.h };
            let src = POINT { x: 0, y: 0 };
            let alpha = if mode == WidgetMode::Floating { self.cfg.opacity.max(20) } else { 255 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
            let tbar_left = self.cfg.tbar_left;
            let dst = taskbar_rects.map(|(pr, nr)| POINT { x: if tbar_left { 0 } else { (nr.left - pr.left) - canvas.w - scale(4) }, y: 0 });
            let r = UpdateLayeredWindow(
                hw,
                HDC::default(),
                dst.as_ref().map(|p| p as *const POINT),
                Some(&size),
                canvas.hdc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            if let Err(e) = r {
                if !self.ulw_logged {
                    self.ulw_logged = true;
                    log(&self.dir, &format!("UpdateLayeredWindow failed: {e}"));
                }
            }
        }
    }

    /// Áp cấu hình mới (từ cửa sổ Options): lưu, đặt lại timer, tạo lại widget.
    fn set_cfg(&mut self, c: Config) {
        let interval_changed = c.interval_ms != self.cfg.interval_ms;
        let mode_changed = c.mode != self.cfg.mode;
        if mode_changed && c.mode == Mode::Taskbar {
            self.taskbar_failed = false;
        }
        self.cfg = c;
        LOCK_POS.store(self.cfg.lock_pos, Ordering::Relaxed);
        PENETRATE.store(self.cfg.mouse_penetrate, Ordering::Relaxed);
        self.cfg.save(&self.dir);
        history::on_theme_changed(self);
        if interval_changed {
            unsafe {
                SetTimer(self.ctl, TIMER_TICK, self.cfg.interval_ms.clamp(200, 60_000), None);
            }
        }
        self.item_w.clear();
        self.sync_runcat_timer();
        self.update_main_icon();
        self.sync_tray();
        self.destroy_widget();
        self.ensure_widget();
        self.redraw();
    }

    fn on_dblclick(&mut self) {
        match self.cfg.dbl_click {
            DblClick::None => {}
            DblClick::Options => options::open(self.lang(), self.cfg.clone()),
            DblClick::History => self.open_history(),
            DblClick::TaskManager => unsafe {
                let _ = ShellExecuteW(None, w!("open"), w!("taskmgr.exe"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            },
        }
    }

    fn save_float_pos(&mut self) {
        if let (Some(w), WidgetMode::Floating) = (self.widget, self.widget_mode) {
            let mut r = RECT::default();
            unsafe {
                if GetWindowRect(w, &mut r).is_ok() {
                    self.cfg.float_x = r.left;
                    self.cfg.float_y = r.top;
                    self.cfg.save(&self.dir);
                }
            }
        }
    }

    // ---------- khay hệ thống ----------
    fn tray_remove(&self, id: u32) {
        let n = nid(self.ctl, id);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &n);
        }
    }

    fn sync_tray(&mut self) {
        let shown: Vec<Shown> = if self.cfg.tray_icons {
            self.store.shown().into_iter().filter(|d| d.percent.is_some() || d.charging).collect()
        } else {
            Vec::new()
        };
        let keep: Vec<&str> = shown.iter().map(|d| d.key.as_str()).collect();
        let gone: Vec<String> = self.tray.keys().filter(|k| !keep.contains(&k.as_str())).cloned().collect();
        for k in gone {
            if let Some(id) = self.tray.remove(&k) {
                self.tray_remove(id);
            }
        }
        let pal = Palette::new(self.is_dark(true));
        let lang = self.lang();
        for d in &shown {
            let existing = self.tray.get(&d.key).copied();
            let id = existing.unwrap_or_else(|| {
                let id = TRAY_ID_BASE + self.next_tray;
                self.next_tray += 1;
                id
            });
            let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
            let text = d.percent.map_or("--".to_string(), |p| p.to_string());
            let color = match d.percent {
                Some(p) if p <= self.cfg.low_battery && !d.charging => pal.low,
                _ if d.charging => pal.charge,
                _ if d.stale => pal.dim,
                _ => pal.text,
            };
            let font_px = if text.len() >= 3 { size * 58 / 100 } else { size * 80 / 100 };
            let items = vec![vec![Seg { text, color, symbol: false }]];
            let mut mw = Vec::new();
            let Some(cv) = gdi::render(Layout {
                items: &items,
                bars: &[],
                bar_color: 0,
                rows: 1,
                font_name: "Segoe UI",
                font_px,
                height: size,
                pad_x: 0,
                gap: 0,
                bg: None,
                min_widths: &mut mw,
                straight_alpha: true,
                fixed_width: Some(size),
                runner: None,
            }) else {
                continue;
            };
            let Some(icon) = cv.into_icon() else { continue };
            let mut n = nid(self.ctl, id);
            n.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
            n.uCallbackMessage = WM_APP_TRAY;
            n.hIcon = icon;
            copy_wstr(&mut n.szTip, &layout::tray_tip(d, lang, self.bh.hours_left(&d.key)));
            unsafe {
                let ok = Shell_NotifyIconW(if existing.is_some() { NIM_MODIFY } else { NIM_ADD }, &n).as_bool();
                if ok {
                    self.tray.insert(d.key.clone(), id);
                }
                let _ = DestroyIcon(icon);
            }
        }
    }

    fn balloon(&mut self, title: &str, text: &str) {
        let mut n = nid(self.ctl, BALLOON_ID);
        n.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_INFO | NIF_SHOWTIP;
        n.uCallbackMessage = WM_APP_TRAY;
        n.dwInfoFlags = NIIF_WARNING;
        unsafe {
            n.hIcon = LoadIconW(None, IDI_WARNING).unwrap_or_default();
        }
        copy_wstr(&mut n.szTip, "TrafficBattery");
        copy_wstr(&mut n.szInfoTitle, title);
        copy_wstr(&mut n.szInfo, text);
        unsafe {
            let ok = Shell_NotifyIconW(if self.balloon_active { NIM_MODIFY } else { NIM_ADD }, &n).as_bool();
            self.balloon_active = ok;
            SetTimer(self.ctl, TIMER_BALLOON, 15_000, None);
        }
    }

    fn end_balloon(&mut self) {
        unsafe {
            let _ = KillTimer(self.ctl, TIMER_BALLOON);
        }
        if self.balloon_active {
            self.tray_remove(BALLOON_ID);
            self.balloon_active = false;
        }
    }

    /// Icon khay luôn hiện: đường vào menu ngay cả khi widget không hiển thị được.
    fn ensure_main_icon(&mut self) {
        if self.main_icon {
            return;
        }
        let mut n = nid(self.ctl, MAIN_ICON_ID);
        n.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
        n.uCallbackMessage = WM_APP_TRAY;
        copy_wstr(&mut n.szTip, "TrafficBattery");
        unsafe {
            n.hIcon = self.make_main_icon().unwrap_or_else(app_icon);
            self.main_icon = Shell_NotifyIconW(NIM_ADD, &n).as_bool();
            let _ = DestroyIcon(n.hIcon);
        }
    }

    fn make_main_icon(&self) -> Option<HICON> {
        if !self.cfg.runcat_tray {
            return None;
        }
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let pal = Palette::new(self.is_dark(true));
        gdi::render_runner_icon(size, self.runcat_source_frame(), self.runcat_frame, pal.text)
    }

    fn update_main_icon(&mut self) {
        if !self.main_icon {
            return;
        }
        let mut n = nid(self.ctl, MAIN_ICON_ID);
        n.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
        n.uCallbackMessage = WM_APP_TRAY;
        let tip = format!(
            "TrafficBattery · CPU {:.0}%  RAM {:.0}%",
            self.sample.cpu, self.sample.mem_pct
        );
        copy_wstr(&mut n.szTip, &tip);
        unsafe {
            let custom = self.make_main_icon();
            n.hIcon = custom.unwrap_or_else(app_icon);
            let _ = Shell_NotifyIconW(NIM_MODIFY, &n);
            if custom.is_some() {
                let _ = DestroyIcon(n.hIcon);
            }
        }
    }

    fn on_taskbar_created(&mut self) {
        // Explorer khởi động lại: icon khay mất, widget mất parent.
        self.tray.clear();
        self.balloon_active = false;
        self.main_icon = false;
        self.taskbar_failed = false;
        self.ensure_main_icon();
        self.destroy_widget();
        self.sync_tray();
        self.ensure_widget();
        self.redraw();
    }

    // ---------- menu ----------
    fn open_history(&mut self) {
        if let Some(hwnd) = history::open(self) {
            self.hist_wnd = Some(hwnd);
        }
    }

    fn on_command(&mut self, cmd: u32, adapters: &[String]) {
        match cmd {
            1 => self.request_refresh(true),
            10 => self.cfg.show_net = !self.cfg.show_net,
            11 => self.cfg.show_cpu = !self.cfg.show_cpu,
            12 => self.cfg.show_mem = !self.cfg.show_mem,
            13 => self.cfg.show_battery = !self.cfg.show_battery,
            14 => self.cfg.show_gpu = !self.cfg.show_gpu,
            15 => self.cfg.show_temp = !self.cfg.show_temp,
            20 => {
                self.cfg.mode = Mode::Taskbar;
                self.taskbar_failed = false;
            }
            21 => self.cfg.mode = Mode::Floating,
            30 => self.cfg.adapter = None,
            31..=99 if cmd >= 31 && ((cmd - 31) as usize) < adapters.len() && cmd < 100 => {
                self.cfg.adapter = Some(adapters[(cmd - 31) as usize].clone())
            }
            100 => self.cfg.theme = Theme::Auto,
            101 => self.cfg.theme = Theme::Light,
            102 => self.cfg.theme = Theme::Dark,
            110 => self.cfg.tray_icons = !self.cfg.tray_icons,
            111 => self.cfg.low_battery_alert = !self.cfg.low_battery_alert,
            112 => util::set_autostart(!util::autostart_enabled()),
            113 => self.cfg.hide_fullscreen = !self.cfg.hide_fullscreen,
            130 => self.cfg.lang = Lang::Auto,
            131 => self.cfg.lang = Lang::En,
            132 => self.cfg.lang = Lang::Vi,
            120 => {
                self.open_history();
                return;
            }
            121 => {
                options::open(self.lang(), self.cfg.clone());
                return;
            }
            300 => self.cfg.runcat_widget = !self.cfg.runcat_widget,
            301 => self.cfg.runcat_tray = !self.cfg.runcat_tray,
            310..=314 => {
                self.cfg.runcat_runner = Runner::from_index((cmd - 310) as usize);
                self.cfg.runcat_custom = None;
            }
            320..=323 => self.cfg.runcat_source = SpeedSource::from_index((cmd - 320) as usize),
            330..=359 => {
                if let Some(cr) = self.custom_runners.get((cmd - 330) as usize) {
                    self.cfg.runcat_custom = Some(cr.name.clone());
                }
            }
            360 => {
                let rdir = self.dir.join("runners");
                runcat::ensure_runners_dir(&rdir);
                let wpath = wide(&rdir.to_string_lossy());
                unsafe {
                    let _ = ShellExecuteW(None, w!("open"), PCWSTR(wpath.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                }
                return;
            }
            361 => {
                let rdir = self.dir.join("runners");
                runcat::ensure_runners_dir(&rdir);
                self.custom_runners = runcat::load_custom_runners(&rdir);
                if let Some(cname) = &self.cfg.runcat_custom {
                    if !self.custom_runners.iter().any(|r| r.name == *cname) {
                        self.cfg.runcat_custom = None;
                    }
                }
            }
            370..=373 => {
                self.cfg.runcat_fps_limit = match cmd {
                    371 => 30,
                    372 => 20,
                    373 => 10,
                    _ => 0,
                };
            }
            380 => {
                super::game::open(
                    self.lang(),
                    self.is_dark(false),
                    self.cfg.backdrop,
                    self.cfg.runcat_runner,
                    self.active_custom_runner().cloned(),
                    self.cfg.endless_high_score,
                );
                return;
            }
            199 => unsafe {
                let _ = PostMessageW(self.ctl, WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            _ => {}
        }
        self.cfg.save(&self.dir);
        self.item_w.clear();
        self.sync_runcat_timer();
        self.update_main_icon();
        self.sync_tray();
        self.destroy_widget();
        self.ensure_widget();
        self.redraw();
    }

    fn shutdown(&mut self) {
        unsafe {
            let _ = KillTimer(self.ctl, TIMER_TICK);
            let _ = KillTimer(self.ctl, TIMER_RUNCAT);
        }
        for id in self.tray.values().copied().collect::<Vec<_>>() {
            self.tray_remove(id);
        }
        self.tray.clear();
        if self.balloon_active {
            self.tray_remove(BALLOON_ID);
        }
        if self.main_icon {
            self.tray_remove(MAIN_ICON_ID);
        }
        self.save_float_pos();
        if let Some(h) = self.hist_wnd.take() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
        self.destroy_widget();
        self.cfg.save(&self.dir);
        self.history.save(&self.dir);
    }
}

fn resolve_runner_source<'a>(cfg: &Config, custom_runners: &'a [CustomRunner], frame_idx: usize) -> RunnerSource<'a> {
    if let Some(name) = cfg.runcat_custom.as_deref() {
        if let Some(cr) = custom_runners.iter().find(|r| r.name == name) {
            return RunnerSource::Custom(&cr.frames[frame_idx % cr.frames.len()]);
        }
    }
    RunnerSource::Builtin(cfg.runcat_runner.frame(frame_idx))
}

struct MenuSnap {
    cfg: Config,
    devices: Vec<Shown>,
    adapters: Vec<String>,
    today: (u64, u64),
    lang: Lang,
    hours: Vec<Option<f32>>,
}

fn menu_flags(checked: bool) -> MENU_ITEM_FLAGS {
    if checked {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING
    }
}

unsafe fn add(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
    let t = wide(text);
    let _ = AppendMenuW(menu, flags, id, PCWSTR(t.as_ptr()));
}

unsafe fn add_sub(menu: HMENU, sub: HMENU, text: &str) {
    let t = wide(text);
    let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, PCWSTR(t.as_ptr()));
}

fn show_menu(ctl: HWND) {
    let Some(snap) = with_app(|a| MenuSnap {
        cfg: a.cfg.clone(),
        devices: a.store.shown(),
        adapters: a.sampler.adapters(),
        today: a.history.day(&a.today),
        lang: a.lang(),
        hours: a.store.shown().iter().map(|d| a.bh.hours_left(&d.key)).collect(),
    }) else {
        return;
    };
    let cmd = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let l = snap.lang;
        for (d, h) in snap.devices.iter().zip(&snap.hours) {
            add(menu, MF_STRING | MF_GRAYED, 0, &layout::tray_tip(d, l, *h));
        }
        add(menu, MF_STRING | MF_GRAYED, 0, &format!("{}: ↓ {}  ↑ {}", tr(l, Key::Today), fmt::bytes(snap.today.0), fmt::bytes(snap.today.1)));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, MF_STRING, 1, tr(l, Key::Refresh));

        let disp = CreatePopupMenu().unwrap_or_default();
        add(disp, menu_flags(snap.cfg.show_net), 10, tr(l, Key::NetSpeed));
        add(disp, menu_flags(snap.cfg.show_cpu), 11, tr(l, Key::Cpu));
        add(disp, menu_flags(snap.cfg.show_mem), 12, tr(l, Key::Memory));
        add(disp, menu_flags(snap.cfg.show_gpu), 14, tr(l, Key::Gpu));
        add(disp, menu_flags(snap.cfg.show_temp), 15, tr(l, Key::Temps));
        add(disp, menu_flags(snap.cfg.show_battery), 13, tr(l, Key::Battery));
        let _ = AppendMenuW(disp, MF_SEPARATOR, 0, PCWSTR::null());
        add(disp, menu_flags(snap.cfg.mode == Mode::Taskbar), 20, tr(l, Key::OnTaskbar));
        add(disp, menu_flags(snap.cfg.mode == Mode::Floating), 21, tr(l, Key::Floating));
        add(disp, menu_flags(snap.cfg.hide_fullscreen), 113, tr(l, Key::HideFullscreen));
        add_sub(menu, disp, tr(l, Key::Display));

        let vi = l == Lang::Vi;
        add(menu, MF_STRING, 380, if vi { "Trò chơi Endless…" } else { "Endless Game…" });
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, MF_STRING, 121, tr(l, Key::Options));
        add(menu, MF_STRING, 120, tr(l, Key::History));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, MF_STRING, 199, tr(l, Key::Exit));

        // Menu tự vẽ (bo góc, Mica/Acrylic) thay cho TrackPopupMenu gốc của Windows.
        menu::run(menu, ctl)
    };
    if cmd != 0 {
        let adapters = snap.adapters;
        with_app(|a| a.on_command(cmd, &adapters));
    }
}

// ---------- window procs ----------

unsafe extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            match wp.0 {
                TIMER_TICK => {
                    with_app(|a| a.tick());
                }
                TIMER_BALLOON => {
                    with_app(|a| a.end_balloon());
                }
                TIMER_DEVCHANGE => {
                    let _ = KillTimer(hwnd, TIMER_DEVCHANGE);
                    with_app(|a| a.request_refresh(false));
                }
                TIMER_RUNCAT => {
                    with_app(|a| a.on_runcat_tick());
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_BATTERY => {
            with_app(|a| a.on_battery());
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP || ev == WM_CONTEXTMENU {
                let _ = PostMessageW(hwnd, WM_APP_MENU, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_APP_DBLCLK => {
            with_app(|a| a.on_dblclick());
            LRESULT(0)
        }
        WM_APP_MENU => {
            show_menu(hwnd);
            LRESULT(0)
        }
        WM_DEVICECHANGE => {
            // Chỉ khi thiết bị thật sự được cắm (0x8000) / rút (0x8004). DBT_DEVNODES_CHANGED (0x0007)
            // bị bỏ qua: chính việc đọc BLE cũng phát sự kiện đó và sẽ gây vòng lặp quét liên tục.
            let ev = wp.0 as u32;
            if ev == 0x8000 || ev == 0x8004 {
                SetTimer(hwnd, TIMER_DEVCHANGE, 3000, None);
            }
            LRESULT(1)
        }
        WM_POWERBROADCAST => {
            if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC || wp.0 as u32 == PBT_APMRESUMESUSPEND {
                SetTimer(hwnd, TIMER_DEVCHANGE, 3000, None);
            }
            LRESULT(1)
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with_app(|a| a.redraw());
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            with_app(|a| a.shutdown());
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            with_app(|a| a.on_taskbar_created());
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn widget_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOVING => {
            snap_moving_window(hwnd, lp);
            LRESULT(1)
        }
        WM_NCHITTEST => {
            if PENETRATE.load(Ordering::Relaxed) {
                LRESULT(HTTRANSPARENT as isize)
            } else if GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 1 && !LOCK_POS.load(Ordering::Relaxed) {
                LRESULT(HTCAPTION as isize)
            } else {
                LRESULT(HTCLIENT as isize)
            }
        }
        WM_LBUTTONDBLCLK | WM_NCLBUTTONDBLCLK => {
            let _ = PostMessageW(ctl_hwnd(), WM_APP_DBLCLK, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            let _ = PostMessageW(ctl_hwnd(), WM_APP_MENU, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
            let floating = GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 1;
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_HOVER | TME_LEAVE | if floating { TME_NONCLIENT } else { Default::default() },
                hwndTrack: hwnd,
                dwHoverTime: 400,
            };
            let _ = TrackMouseEvent(&mut t);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSEHOVER | WM_NCMOUSEHOVER => {
            with_app(|a| a.show_tip());
            LRESULT(0)
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            with_app(|a| a.hide_tip());
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            with_app(|a| a.save_float_pos());
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Snap a dragged floating window to the monitor edges and work-area edges
/// (the latter follow the taskbar position).
pub(super) unsafe fn snap_moving_window(hwnd: HWND, lp: LPARAM) {
    if lp.0 == 0 {
        return;
    }
    let rect = &mut *(lp.0 as *mut RECT);
    let monitor = MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return;
    }
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    // Prefer the work-area boundary: it is the taskbar-facing edge, while
    // rcMonitor may lie behind a taskbar docked to that side of the screen.
    let threshold = (24 * dpi / 96).max(12);
    let snap = |edge: &mut i32, work: i32, monitor: i32| {
        if (*edge - work).abs() <= threshold {
            *edge = work;
        } else if (*edge - monitor).abs() <= threshold {
            *edge = monitor;
        }
    };
    snap(&mut rect.left, info.rcWork.left, info.rcMonitor.left);
    snap(&mut rect.right, info.rcWork.right, info.rcMonitor.right);
    snap(&mut rect.top, info.rcWork.top, info.rcMonitor.top);
    snap(&mut rect.bottom, info.rcWork.bottom, info.rcMonitor.bottom);
}

// ---------- worker pin ----------

fn spawn_worker(ctl: HWND, inbox: BatteryBox, rx: mpsc::Receiver<bool>) {
    let ctl_raw = ctl.0 as isize;
    std::thread::spawn(move || {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let mut cycle = 0u32;
        loop {
            let started = Instant::now();
            // GATT dự phòng chỉ chạy lần đầu và mỗi 10 chu kỳ (~10 phút).
            let v = drivers::poll_all(cycle % 10 == 0);
            cycle = cycle.wrapping_add(1);
            if let Ok(mut g) = inbox.lock() {
                *g = Some(v);
            }
            unsafe {
                let _ = PostMessageW(HWND(ctl_raw as *mut core::ffi::c_void), WM_APP_BATTERY, WPARAM(0), LPARAM(0));
            }
            match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(first) => {
                    let mut manual = first;
                    while let Ok(m) = rx.try_recv() {
                        manual |= m;
                    }
                    if !manual {
                        let el = started.elapsed();
                        if el < Duration::from_secs(20) {
                            std::thread::sleep(Duration::from_secs(20) - el);
                        }
                        while rx.try_recv().is_ok() {}
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
}

// ---------- CLI ----------

fn console_write(s: &str) {
    use std::io::Write;
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
        let _ = f.write_all(s.as_bytes());
    }
}

fn cli_list() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mut out = String::new();
    for s in drivers::poll_all(true) {
        let lvl = s.percent.map_or("?".to_string(), |p| format!("{p}%"));
        out.push_str(&format!(
            "{:<24} {:>5}{}{}  [{}]\r\n",
            s.name,
            lvl,
            if s.charging { "  charging" } else { "" },
            if s.asleep { "  asleep" } else { "" },
            s.via
        ));
    }
    if out.is_empty() {
        out.push_str("No devices found\r\n");
    }
    console_write(&out);
}

fn register_classes(hinst: HINSTANCE) {
    unsafe {
        let ctl = WNDCLASSW { lpfnWndProc: Some(ctl_proc), hInstance: hinst, lpszClassName: CTL_CLASS, hIcon: app_icon(), ..Default::default() };
        RegisterClassW(&ctl);
        let wd = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(widget_proc),
            hInstance: hinst,
            lpszClassName: WIDGET_CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wd);
    }
}

pub fn run() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    unsafe {
        if arg == "--quit" {
            if let Ok(h) = FindWindowW(CTL_CLASS, PCWSTR::null()) {
                let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return;
        }
        if arg == "--list" {
            cli_list();
            return;
        }

        // Chỉ một instance.
        let _mutex = CreateMutexW(None, true, w!("Local\\TrafficBattery.Single")).ok();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        register_classes(hinst);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);

        let Ok(ctl) = CreateWindowExW(WINDOW_EX_STYLE(0), CTL_CLASS, w!("TrafficBatteryCtl"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, hinst, None)
        else {
            return;
        };
        CTL.store(ctl.0 as isize, Ordering::Relaxed);

        let dir = std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("TrafficBattery")).unwrap_or_else(|| PathBuf::from("."));
        let cfg = Config::load(&dir);
        let dir2 = dir.clone();
        let history = History::load(&dir);
        let (tx, rx) = mpsc::channel();
        let inbox: BatteryBox = Arc::new(Mutex::new(None));

        let rdir = dir.join("runners");
        runcat::ensure_runners_dir(&rdir);
        let custom_runners = runcat::load_custom_runners(&rdir);
        let drives = hw::storage_info();

        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                cfg,
                dir,
                ctl,
                widget: None,
                widget_mode: WidgetMode::Floating,
                store: Store::default(),
                alerts: AlertTracker::default(),
                sampler: Sampler::new(),
                sample: Sample::default(),
                history,
                today: util::local_date(),
                ticks: 0,
                item_w: Vec::new(),
                tray: HashMap::new(),
                next_tray: 0,
                balloon_active: false,
                inbox: inbox.clone(),
                refresh_tx: tx,
                bh: BatteryHistory::load(&dir2),
                hw: Hw::new(),
                cpu_temp: None,
                gpu_temp: None,
                tip: None,
                hist_wnd: None,
                hidden: false,
                taskbar_failed: false,
                main_icon: false,
                ulw_logged: false,
                traffic_tip_day: String::new(),
                mem_tip_armed: true,
                runcat_frame: 0,
                runcat_interval: 0,
                custom_runners,
                drives,
            });
        });
        spawn_worker(ctl, inbox, rx);
        with_app(|a| {
            LOCK_POS.store(a.cfg.lock_pos, Ordering::Relaxed);
            PENETRATE.store(a.cfg.mouse_penetrate, Ordering::Relaxed);
        });
        let iv = with_app(|a| a.cfg.interval_ms.clamp(200, 60_000)).unwrap_or(1000);
        SetTimer(ctl, TIMER_TICK, iv, None);
        with_app(|a| {
            log(&a.dir, &format!("started v{} mode={:?}", env!("CARGO_PKG_VERSION"), a.cfg.mode));
            a.sync_runcat_timer();
            a.ensure_main_icon();
            a.ensure_widget();
            a.redraw();
            log(&a.dir, &format!("widget present: {}", a.widget.is_some()));
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if options::pre_translate(&msg) {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
