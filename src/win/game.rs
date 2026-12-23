//! RunCat 365 Endless Runner mini-game (Space / Up / Click to jump).

use super::app::save_endless_best;
use super::util::wide;
use crate::config::Lang;
use crate::runcat::{self, CustomRunner, Runner};
use std::cell::RefCell;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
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

pub fn open(lang: Lang, dark: bool, runner: Runner, custom: Option<CustomRunner>, best: u32) {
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
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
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
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );

        GAME.with(|g| {
            *g.borrow_mut() = Some(GameState {
                hwnd,
                dark,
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
    }
}

unsafe fn paint_game(hwnd: HWND, st: &GameState) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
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

    let sx = w as f32 / 544.0;
    let sy = h as f32 / 220.0;
    let ground_y = (176.0 * sy).round() as i32;

    {
        let px = cv.px();
        px.fill(0xFF000000 | bg);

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

    // Draw crisp Segoe UI HUD text on top
    SetBkMode(cv.hdc, TRANSPARENT);
    let fname = wide("Segoe UI");
    let f_hud = CreateFontW(
        -(15.0 * sy).round().max(13.0) as i32,
        0, 0, 0, FW_SEMIBOLD.0 as i32, 0, 0, 0,
        DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32, DEFAULT_PITCH.0 as u32, PCWSTR(fname.as_ptr()),
    );
    let f_big = CreateFontW(
        -(22.0 * sy).round().max(18.0) as i32,
        0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0,
        DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32, DEFAULT_PITCH.0 as u32, PCWSTR(fname.as_ptr()),
    );
    let rgb = |c: u32| COLORREF(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF));
    let old = SelectObject(cv.hdc, f_hud);
    let vi = st.lang == Lang::Vi;

    SetTextColor(cv.hdc, rgb(muted));
    let hint = wide(if vi { "Space / Click: Nhảy (nhảy đúp được)" } else { "Space / Click: Jump (double-jump)" });
    let _ = TextOutW(cv.hdc, 16, 12, &hint);

    SetTextColor(cv.hdc, rgb(fg));
    let score_txt = wide(&format!(
        "{}: {:05}   ·   {}: {:05}",
        if vi { "Điểm" } else { "Score" },
        st.score,
        if vi { "Kỷ lục" } else { "Best" },
        st.best
    ));
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(cv.hdc, &score_txt, &mut sz);
    let _ = TextOutW(cv.hdc, (w - sz.cx - 16).max(16), 12, &score_txt);

    if st.game_over {
        SelectObject(cv.hdc, f_big);
        SetTextColor(cv.hdc, rgb(accent));
        let go = wide("GAME OVER");
        let _ = GetTextExtentPoint32W(cv.hdc, &go, &mut sz);
        let _ = TextOutW(cv.hdc, (w - sz.cx) / 2, h / 2 - sz.cy - 6, &go);

        SelectObject(cv.hdc, f_hud);
        SetTextColor(cv.hdc, rgb(muted));
        let sub = wide(if vi { "Nhấn Space hoặc Click để chơi lại" } else { "Press Space or Click to Restart" });
        let _ = GetTextExtentPoint32W(cv.hdc, &sub, &mut sz);
        let _ = TextOutW(cv.hdc, (w - sz.cx) / 2, h / 2 + 4, &sub);
    }

    SelectObject(cv.hdc, old);
    let _ = DeleteObject(f_hud);
    let _ = DeleteObject(f_big);

    let _ = BitBlt(hdc, 0, 0, w, h, cv.hdc, 0, 0, SRCCOPY);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn game_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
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
