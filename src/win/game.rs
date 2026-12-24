//! RunCat 365 Endless Runner mini-game (Space / Up / Click to jump).

use super::app::save_endless_best;
use super::util::wide;
use crate::config::{Backdrop, Lang};
use crate::runcat::{self, CustomRunner, Runner};
use super::gdi::over_px;
use super::app::style;
use std::cell::RefCell;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_R, VK_SPACE, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::*;

const GAME_CLASS: PCWSTR = w!("TrafficBatteryEndless");
const TIMER_GAME: usize = 1;

struct Obstacle {
    x: f32,
    w: f32,
    h: f32,
    passed: bool,
}

struct GameState {
    hwnd: HWND,
    dark: bool,
    backdrop: Backdrop,
    glass: bool,
    cap_hover: Option<u8>,
    lang: Lang,
    runner: Runner,
    custom: Option<CustomRunner>,
    y: f32,
    vy: f32,
    jumps: u8,
    obstacles: Vec<Obstacle>,
    spawn_cd: f32,
    speed: f32,
    score: u32,
    best: u32,
    frame_idx: usize,
    tick_acc: u32,
    ground_off: f32,
    game_over: bool,
    rng: u32,
}

impl GameState {
    fn next_rand(&mut self) -> u32 {
        self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
        self.rng
    }

    fn reset(&mut self) {
        self.y = 0.0;
        self.vy = 0.0;
        self.jumps = 0;
        self.obstacles.clear();
        self.spawn_cd = 45.0;
        self.speed = 4.6;
        self.score = 0;
        self.game_over = false;
    }

    fn jump(&mut self) {
        if self.game_over {
            self.reset();
            return;
        }
        if self.jumps < 2 {
            self.vy = 9.8;
            self.jumps += 1;
        }
    }

    fn step(&mut self) {
        if self.game_over {
            return;
        }
        // Physics (logical coords: ground at y = 0, up is positive)
        self.y += self.vy;
        self.vy -= 0.58;
        if self.y <= 0.0 {
            self.y = 0.0;
            self.vy = 0.0;
            self.jumps = 0;
        }

        self.speed = (4.6 + (self.score as f32) * 0.008).min(11.5);
        self.ground_off = (self.ground_off + self.speed) % 24.0;

        self.tick_acc += 1;
        if self.tick_acc >= 4 {
            self.tick_acc = 0;
            self.frame_idx = self.frame_idx.wrapping_add(1);
            self.score = self.score.saturating_add(1);
            if self.score > self.best {
                self.best = self.score;
            }
        }

        self.spawn_cd -= 1.0;
        if self.spawn_cd <= 0.0 {
            let r = self.next_rand();
            let h = 22.0 + (r % 18) as f32;
            let w = 14.0 + ((r >> 8) % 12) as f32;
            self.obstacles.push(Obstacle { x: 580.0, w, h, passed: false });
            let min_gap = (48.0 - (self.speed - 4.6) * 2.5).max(26.0);
            self.spawn_cd = min_gap + ((r >> 16) % 38) as f32;
        }

        for ob in &mut self.obstacles {
            ob.x -= self.speed;
            if !ob.passed && ob.x + ob.w < 54.0 {
                ob.passed = true;
                self.score = self.score.saturating_add(5);
                if self.score > self.best {
                    self.best = self.score;
                }
            }
        }
        self.obstacles.retain(|o| o.x + o.w > -20.0);

        // Collision check (player box at x = [56..82], y = [self.y .. self.y + 26])
        let px0 = 58.0;
        let px1 = 80.0;
        let py0 = self.y;
        let py1 = self.y + 26.0;
        for ob in &self.obstacles {
            let ox0 = ob.x + 2.0;
            let ox1 = ob.x + ob.w - 2.0;
            let oy1 = ob.h - 2.0;
            if px1 > ox0 && px0 < ox1 && py0 < oy1 && py1 > 0.0 {
                self.game_over = true;
                let best = self.best;
                save_endless_best(best);
                break;
            }
        }
    }
}

thread_local! {
    static GAME: RefCell<Option<GameState>> = const { RefCell::new(None) };
}

pub fn open(lang: Lang, dark: bool, backdrop: Backdrop, runner: Runner, custom: Option<CustomRunner>, best: u32) {
    let existing = GAME.with(|g| g.borrow().as_ref().map(|s| s.hwnd));
    if let Some(h) = existing {
        unsafe {
            if IsWindow(h).as_bool() {
                let _ = SetForegroundWindow(h);
                return;
            }
        }
    }
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cls = WNDCLASSW {
            lpfnWndProc: Some(game_proc),
            hInstance: hinst,
            lpszClassName: GAME_CLASS,
            hIcon: super::app::app_icon(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&cls);

        let title = wide(if lang == Lang::Vi { "RunCat 365 – Trò chơi Endless" } else { "RunCat 365 – Endless Game" });
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            GAME_CLASS,
            PCWSTR(title.as_ptr()),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            560,
            260,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let sc = |v: i32| v * dpi / 96;
        let _ = SetWindowPos(hwnd, None, 0, 0, sc(560), sc(260), SWP_NOMOVE | SWP_NOZORDER);
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut mi).as_bool() {
            let ww = sc(560);
            let hh = sc(260);
            let x = (mi.rcWork.right - ww).max(mi.rcWork.left);
            let y = (mi.rcWork.bottom - hh).max(mi.rcWork.top);
            let _ = SetWindowPos(hwnd, None, x, y, ww, hh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&corner) as u32,
        );
        let mg = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let glass = style::apply_backdrop(hwnd, dark, backdrop, mg);

        GAME.with(|g| {
            *g.borrow_mut() = Some(GameState {
                hwnd,
                dark,
                backdrop,
                glass,
                cap_hover: None,
                lang,
                runner,
                custom,
                y: 0.0,
                vy: 0.0,
                jumps: 0,
                obstacles: Vec::new(),
                spawn_cd: 40.0,
                speed: 4.6,
                score: 0,
                best,
                frame_idx: 0,
                tick_acc: 0,
                ground_off: 0.0,
                game_over: false,
                rng: (super::util::tick() as u32).max(1),
            });
        });
        SetTimer(hwnd, TIMER_GAME, 16, None);
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        // Reapply after the popup is visible; DWM can reject backdrop changes
        // for a not-yet-shown window on some Windows builds.
        let mg = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let glass = style::apply_backdrop(hwnd, dark, backdrop, mg);
        GAME.with(|g| {
            if let Some(st) = g.borrow_mut().as_mut() {
                st.glass = glass;
            }
        });
        let _ = InvalidateRect(hwnd, None, false);
    }
}

unsafe fn paint_game(hwnd: HWND, st: &GameState) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        let _ = EndPaint(hwnd, &ps);
        return;
    }

    let Some(mut cv) = super::gdi::Canvas::new(w, h) else {
        let _ = EndPaint(hwnd, &ps);
        return;
    };

    let (bg, fg, muted, ground_col, ob_col, accent) = if st.dark {
        (0x181A20u32, 0xF3F4F6u32, 0x9CA3AFu32, 0x3A3F4Bu32, 0xF59E0Bu32, 0x38BDF8u32)
    } else {
        (0xF8FAFCu32, 0x18181Bu32, 0x64748Bu32, 0xCBD5E1u32, 0xD97706u32, 0x0284C7u32)
    };

    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let cols = style::colors(st.dark, st.glass, st.backdrop == Backdrop::Acrylic, dpi);
    style::paint_backdrop(&mut cv, &cols);
    let title_h = style::scale(dpi, style::TITLE_H);
    let body_h = (h - title_h).max(1);
    let sx = w as f32 / 544.0;
    let sy = body_h as f32 / 220.0;
    let ground_y = title_h + (176.0 * sy).round() as i32;

    {
        let px = cv.px();
        let bg_alpha = if !st.glass { 255 } else if st.backdrop == Backdrop::Acrylic { 120 } else { 175 };
        px.fill(over_px(0, bg, bg_alpha));

        let fill = |px: &mut [u32], x0: i32, y0: i32, rw: i32, rh: i32, c: u32| {
            let argb = 0xFF000000 | c;
            for yy in y0.max(0)..(y0 + rh).min(h) {
                for xx in x0.max(0)..(x0 + rw).min(w) {
                    px[(yy * w + xx) as usize] = argb;
                }
            }
        };

        // Ground line + scrolling dashes
        fill(px, 0, ground_y, w, 2, ground_col);
        let mut gx = -(st.ground_off * sx) as i32;
        while gx < w {
            fill(px, gx, ground_y + 8, (10.0 * sx) as i32, 2, ground_col);
            gx += (24.0 * sx) as i32;
        }

        // Obstacles
        for ob in &st.obstacles {
            let ox = (ob.x * sx).round() as i32;
            let ow = (ob.w * sx).round() as i32;
            let oh = (ob.h * sy).round() as i32;
            fill(px, ox, ground_y - oh, ow, oh, ob_col);
            // Small top highlight
            fill(px, ox + 2, ground_y - oh, (ow - 4).max(1), 3, 0xFFFFFF);
        }

        // Player runner sprite
        let r_size = (32.0 * sy.min(sx)).round().max(24.0) as i32;
        let rx = (54.0 * sx).round() as i32;
        let ry = ground_y - r_size - (st.y * sy).round() as i32;
        let r_col = if st.game_over { 0xFF5A5A } else { fg };
        if let Some(cr) = &st.custom {
            let f = &cr.frames[st.frame_idx % cr.frames.len()];
            runcat::blit_custom_frame(px, w, h, rx, ry, r_size, f, r_col, st.frame_idx, false);
        } else {
            let f = st.runner.frame(st.frame_idx);
            runcat::blit_sprite(px, w, h, rx, ry, r_size, f, r_col, st.frame_idx, false);
        }
    }

    // HUD: vẽ qua mặt nạ alpha (TextOutW trực tiếp sẽ để alpha = 0 và chữ bị trong suốt trên nền kính).
    let f_hud = style::mk_font(style::scale(dpi, 16), 600, "Segoe UI", ANTIALIASED_QUALITY.0 as u32);
    let f_big = style::mk_font((22.0 * sy).round().max(18.0) as i32, 700, "Segoe UI", ANTIALIASED_QUALITY.0 as u32);
    let vi = st.lang == Lang::Vi;
    let flags = DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX;

    let mut score_x = style::scale(dpi, 16);
    let score_y = title_h + style::scale(dpi, 13);
    let line_h = style::scale(dpi, 24);
    for (label, value) in [
        (if vi { "Điểm " } else { "Score " }, format!("{:05}", st.score)),
        (if vi { "Kỷ lục " } else { "Best " }, format!("{:05}", st.best)),
    ] {
        for (text, color) in [(label, muted), (value.as_str(), accent)] {
            let tw = style::text_width(f_hud, text);
            let rc = RECT { left: score_x, top: score_y, right: score_x + tw, bottom: score_y + line_h };
            style::draw_text(&mut cv, f_hud, text, rc, flags, color, 255);
            score_x += tw;
        }
        score_x += style::scale(dpi, 24);
    }

    if st.game_over {
        let mid = title_h + body_h / 2;
        let center = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        let go = RECT { left: 0, top: mid - style::scale(dpi, 40), right: w, bottom: mid };
        style::draw_text(&mut cv, f_big, "GAME OVER", go, center, accent, 255);
        let hint = RECT { left: 0, top: mid + style::scale(dpi, 2), right: w, bottom: mid + style::scale(dpi, 28) };
        let msg = if vi { "Nhấn Space hoặc Click để chơi lại" } else { "Press Space or Click to Restart" };
        style::draw_text(&mut cv, f_hud, msg, hint, center, muted, 255);
    }

    let _ = DeleteObject(f_hud);
    let _ = DeleteObject(f_big);

    let f_title = style::mk_font(style::scale(dpi, 13), 600, "Segoe UI", ANTIALIASED_QUALITY.0 as u32);
    style::paint_title_bar(&mut cv, w, &cols, &style::Caption {
        title: if vi { "RunCat 365 – Trò chơi Endless" } else { "RunCat 365 – Endless Game" },
        active: GetForegroundWindow() == hwnd,
        hover: st.cap_hover,
        font: f_title,
    });
    let _ = DeleteObject(f_title);

    style::present_canvas(dc, &cv, w, h);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn game_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOVING => {
            super::app::snap_moving_window(hwnd, lp);
            LRESULT(1)
        }
        WM_NCCALCSIZE => {
            if wp.0 != 0 { LRESULT(0) } else { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            let size = style::scale(dpi, 560);
            let height = style::scale(dpi, 260);
            let mmi = &mut *(lp.0 as *mut MINMAXINFO);
            mmi.ptMinTrackSize = POINT { x: size, y: height };
            mmi.ptMaxTrackSize = POINT { x: size, y: height };
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let sx = (lp.0 & 0xFFFF) as i16 as i32;
            let sy = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            let (x, y, width) = (sx - rc.left, sy - rc.top, rc.right - rc.left);
            let title_h = style::scale(GetDpiForWindow(hwnd).max(96) as i32, style::TITLE_H);
            if y >= 0 && y < title_h {
                let from_right = width - x;
                if from_right <= style::scale(GetDpiForWindow(hwnd).max(96) as i32, style::CAP_BTN_W) {
                    LRESULT(HTCLOSE as isize)
                } else if from_right <= style::scale(GetDpiForWindow(hwnd).max(96) as i32, style::CAP_BTN_W * 2) {
                    LRESULT(HTMINBUTTON as isize)
                } else {
                    LRESULT(HTCAPTION as isize)
                }
            } else {
                LRESULT(HTCLIENT as isize)
            }
        }
        WM_NCMOUSEMOVE => {
            let hit = wp.0 as u32;
            let hover = if hit == HTMINBUTTON { Some(0) } else if hit == HTCLOSE { Some(1) } else { None };
            let changed = GAME.with(|g| {
                if let Some(st) = g.borrow_mut().as_mut() {
                    if st.cap_hover != hover { st.cap_hover = hover; true } else { false }
                } else { false }
            });
            if changed { let _ = InvalidateRect(hwnd, None, false); }
            let mut t = windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32,
                dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE | windows::Win32::UI::Input::KeyboardAndMouse::TME_NONCLIENT,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut t);
            LRESULT(0)
        }
        WM_NCMOUSELEAVE => {
            GAME.with(|g| { if let Some(st) = g.borrow_mut().as_mut() { st.cap_hover = None; } });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN => {
            match wp.0 as u32 {
                HTCLOSE => { let _ = SendMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)); LRESULT(0) }
                HTMINBUTTON => { let _ = SendMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)); LRESULT(0) }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        WM_TIMER => {
            GAME.with(|g| {
                if let Some(st) = g.borrow_mut().as_mut() {
                    st.step();
                }
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_SPACE.0 || vk == VK_UP.0 || vk == VK_R.0 {
                GAME.with(|g| {
                    if let Some(st) = g.borrow_mut().as_mut() {
                        if vk == VK_R.0 && st.game_over {
                            st.reset();
                        } else {
                            st.jump();
                        }
                    }
                });
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            GAME.with(|g| {
                if let Some(st) = g.borrow_mut().as_mut() {
                    st.jump();
                }
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_NCACTIVATE => {
            let _ = InvalidateRect(hwnd, None, false);
            style::keep_backdrop_active(hwnd)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            GAME.with(|g| {
                if let Some(st) = g.borrow().as_ref() {
                    paint_game(hwnd, st);
                } else {
                    let mut ps = PAINTSTRUCT::default();
                    BeginPaint(hwnd, &mut ps);
                    let _ = EndPaint(hwnd, &ps);
                }
            });
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = KillTimer(hwnd, TIMER_GAME);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_GAME);
            GAME.with(|g| *g.borrow_mut() = None);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
