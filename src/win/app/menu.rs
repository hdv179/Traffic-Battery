//! Menu ngữ cảnh tự vẽ cho biểu tượng khay / widget: cửa sổ popup bo góc, nền Mica/Acrylic,
//! cùng phong cách với cửa sổ Options và Lịch sử lưu lượng.
//!
//! `show_menu` trong `app.rs` vẫn dựng cây `HMENU` như cũ (giữ nguyên id lệnh, dấu tích, mục mờ,
//! dấu phân cách, menu con); ở đây ta đọc cây đó sang cấu trúc riêng, huỷ `HMENU` rồi tự vẽ và
//! chạy vòng lặp thông điệp lồng nhau (mỗi cấp menu con là một lời gọi đệ quy).

use super::style::{self, Colors};
use super::with_app;
use super::super::gdi::Canvas;
use crate::config::Backdrop;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const MENU_CLASS: windows::core::PCWSTR = w!("TrafficBatteryMenu");
/// Thông điệp nội bộ: yêu cầu một cấp menu đóng lại (wParam = BACK hoặc CANCEL).
const WM_MENU_DISMISS: u32 = WM_APP + 0x40;

// Kết quả của một cấp menu.
const BACK: u8 = 1; // đóng cấp này, cấp cha vẫn mở (phím Trái / rê chuột sang mục khác)
const CANCEL: u8 = 2; // đóng toàn bộ menu, không chọn gì
const SELECT: u8 = 3; // chọn một lệnh (id nằm trong Outcome.id)

// Kích thước logic (px ở 96 DPI).
const ITEM_H: i32 = 32;
const SEP_H: i32 = 9;
const PAD_X: i32 = 6;
const PAD_Y: i32 = 6;
/// Bề rộng cột dấu tích bên trái chữ.
const GUTTER: i32 = 28;
const MIN_W: i32 = 188;
const MAX_W: i32 = 520;

#[derive(Clone, Copy)]
struct Style {
    dark: bool,
    backdrop: Backdrop,
    dpi: i32,
}

#[derive(Clone)]
struct Item {
    label: String,
    id: u32,
    checked: bool,
    disabled: bool,
    sep: bool,
    sub: Option<Rc<Vec<Item>>>,
}

struct Outcome {
    kind: u8,
    id: u32,
}

struct MenuWin {
    hwnd: HWND,
    items: Rc<Vec<Item>>,
    c: Colors,
    dpi: i32,
    f_body: HFONT,
    f_icon: HFONT,
    w: i32,
    h: i32,
    /// Toạ độ dọc (top, bottom) của từng hàng.
    rows: Vec<(i32, i32)>,
    hover: Option<usize>,
    level: usize,
    activated: bool,
    child: Option<HWND>,
    /// Menu này mở về bên trái menu cha (hết chỗ bên phải).
    leftward: bool,
    open_sub: Option<usize>,
    done: bool,
    kind: u8,
    result: u32,
}

enum Anchor {
    Cursor(POINT),
    Sub {
        parent: HWND,
        pstate: Rc<RefCell<MenuWin>>,
        top: i32,
        bottom: i32,
    },
}

thread_local! {
    static CLASS_OK: Cell<bool> = const { Cell::new(false) };
    static IN_MENU: Cell<bool> = const { Cell::new(false) };
}

/// Bỏ ký hiệu phím nóng '&' (nếu tên adapter / skin / chuỗi dịch có chứa).
fn strip_accel(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            if it.peek() == Some(&'&') {
                out.push('&');
                it.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Chuyển cây HMENU (kể cả menu con) sang cấu trúc riêng; gộp các dấu phân cách liền nhau / ở đầu / cuối.
unsafe fn read_menu(menu: HMENU) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let cnt = GetMenuItemCount(menu);
    for i in 0..cnt {
        let state = GetMenuState(menu, i as u32, MF_BYPOSITION);
        if state == u32::MAX {
            continue;
        }
        let sub_h = GetSubMenu(menu, i);
        // Lưu ý: với mục có menu con, GetMenuState nhét số mục của menu con vào các bit cao
        // (dịch 8 bit) — trùng với cờ MF_SEPARATOR (0x800) khi số mục thuộc 8..16, 24..32...
        // Nên chỉ coi là dấu phân cách khi mục không có menu con kèm theo.
        if sub_h.is_invalid() && state & MF_SEPARATOR.0 != 0 {
            if !out.is_empty() && !out.last().map_or(true, |it| it.sep) {
                out.push(Item { label: String::new(), id: 0, checked: false, disabled: true, sep: true, sub: None });
            }
            continue;
        }
        let mut buf = [0u16; 512];
        let n = GetMenuStringW(menu, i as u32, Some(&mut buf), MF_BYPOSITION);
        let label = if n > 0 { strip_accel(&String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())])) } else { String::new() };
        let sub = if !sub_h.is_invalid() {
            let items = read_menu(sub_h);
            if items.is_empty() {
                None
            } else {
                Some(Rc::new(items))
            }
        } else {
            None
        };
        let id = if sub.is_some() { 0 } else { GetMenuItemID(menu, i) };
        out.push(Item {
            label,
            id,
            checked: state & MF_CHECKED.0 != 0,
            disabled: state & (MF_GRAYED.0 | MF_DISABLED.0) != 0,
            sep: false,
            sub,
        });
    }
    while out.last().map_or(false, |it| it.sep) {
        out.pop();
    }
    out
}

unsafe fn ensure_class(hinst: HINSTANCE) {
    CLASS_OK.with(|ok| {
        if !ok.get() {
            let cls = WNDCLASSW {
                style: WNDCLASS_STYLES(0), // bóng đổ do DWM vẽ (WS_THICKFRAME)
                lpfnWndProc: Some(menu_proc),
                hInstance: hinst,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: MENU_CLASS,
                ..Default::default()
            };
            RegisterClassW(&cls);
            ok.set(true);
        }
    });
}

unsafe fn work_rect(mon: HMONITOR) -> RECT {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        mi.rcWork
    } else {
        RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) }
    }
}

/// Điểm vào: đọc cây HMENU, huỷ nó, hiển thị menu tại con trỏ và trả về id lệnh được chọn (0 nếu bỏ qua).
pub fn run(menu: HMENU, ctl: HWND) -> u32 {
    unsafe {
        let items = Rc::new(read_menu(menu));
        let _ = DestroyMenu(menu); // huỷ luôn các submenu
        if items.is_empty() || items.iter().all(|it| it.sep) {
            return 0;
        }
        if IN_MENU.with(|f| f.replace(true)) {
            return 0;
        }
        let (dark, backdrop) = with_app(|a| (a.is_dark(false), a.cfg.backdrop)).unwrap_or((true, Backdrop::None));
        let dpi = GetDpiForWindow(ctl).max(96) as i32;
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let sty = Style { dark, backdrop, dpi };
        let out = run_level(items, sty, 0, Anchor::Cursor(pt), None);
        IN_MENU.with(|f| f.set(false));
        if out.kind == SELECT {
            out.id
        } else {
            0
        }
    }
}

impl MenuWin {
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return None;
        }
        self.rows.iter().position(|&(t, b)| y >= t && y < b)
    }

    fn usable(&self, i: usize) -> bool {
        self.items.get(i).map_or(false, |it| !it.sep && !it.disabled)
    }

    /// Mục dùng được kế tiếp / trước đó (bỏ qua dấu phân cách và mục mờ), vòng tròn.
    fn step(&self, from: Option<usize>, dir: i32) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        let start = match from {
            Some(i) => i as i32,
            None => {
                if dir > 0 {
                    -1
                } else {
                    n as i32
                }
            }
        };
        let mut i = start;
        for _ in 0..n {
            i = (i + dir).rem_euclid(n as i32);
            if self.usable(i as usize) {
                return Some(i as usize);
            }
        }
        None
    }

    fn edge(&self, last: bool) -> Option<usize> {
        if last {
            (0..self.items.len()).rev().find(|&i| self.usable(i))
        } else {
            (0..self.items.len()).find(|&i| self.usable(i))
        }
    }
}

unsafe fn state_of<'a>(hwnd: HWND) -> Option<&'a RefCell<MenuWin>> {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<MenuWin>;
    if p.is_null() {
        None
    } else {
        Some(&*p)
    }
}

unsafe fn build_level(items: Rc<Vec<Item>>, sty: Style, level: usize, owner: Option<HWND>) -> Option<(HWND, Rc<RefCell<MenuWin>>)> {
    let dpi = sty.dpi;
    let sc = |v: i32| style::scale(dpi, v);
    let f_body = style::aa_font(dpi, 14, 400, "Segoe UI");
    let f_icon = style::aa_font(dpi, 11, 400, "Segoe MDL2 Assets");
    let fail = |hwnd: Option<HWND>| -> Option<(HWND, Rc<RefCell<MenuWin>>)> {
        for f in [f_body, f_icon] {
            if !f.is_invalid() {
                let _ = DeleteObject(f);
            }
        }
        let _ = hwnd;
        None
    };

    // Bề rộng theo mục dài nhất, có giới hạn trên (chữ dài sẽ được cắt bằng dấu ba chấm).
    let mut w = sc(MIN_W);
    for it in items.iter() {
        if it.sep {
            continue;
        }
        let tw = style::text_width(f_body, &it.label);
        let tail = if it.sub.is_some() { sc(30) } else { sc(12) };
        w = w.max(sc(PAD_X + GUTTER) + tw + tail + sc(PAD_X));
    }
    w = w.min(sc(MAX_W));
    let mut rows = Vec::with_capacity(items.len());
    let mut y = sc(PAD_Y);
    for it in items.iter() {
        let ih = if it.sep { sc(SEP_H) } else { sc(ITEM_H) };
        rows.push((y, y + ih));
        y += ih;
    }
    let h = y + sc(PAD_Y);

    let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
    ensure_class(hinst);
    let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | if owner.is_some() { WS_EX_NOACTIVATE } else { WINDOW_EX_STYLE(0) };
    let state = Rc::new(RefCell::new(MenuWin {
        hwnd: HWND::default(),
        items,
        c: style::colors(sty.dark, false, false, dpi),
        dpi,
        f_body,
        f_icon,
        w,
        h,
        rows,
        hover: None,
        level,
        activated: false,
        child: None,
        leftward: false,
        open_sub: None,
        done: false,
        kind: 0,
        result: 0,
    }));
    let ptr = Rc::as_ptr(&state) as *const core::ffi::c_void;
    let Ok(hwnd) = CreateWindowExW(ex, MENU_CLASS, windows::core::PCWSTR::null(), WS_POPUP | WS_THICKFRAME, 0, 0, w, h, owner.unwrap_or_default(), None, hinst, Some(ptr)) else {
        return fail(None);
    };
    state.borrow_mut().hwnd = hwnd;
    // Khung DWM phủ toàn cửa sổ (-1) để Mica/Acrylic hiện sau lớp phủ mờ ta vẽ.
    let mg = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    let glass = style::apply_backdrop(hwnd, sty.dark, sty.backdrop, mg);
    state.borrow_mut().c = style::colors(sty.dark, glass, sty.backdrop == Backdrop::Acrylic, dpi);
    Some((hwnd, state))
}

unsafe fn present(hwnd: HWND, state: &Rc<RefCell<MenuWin>>, anchor: &Anchor, sty: Style) {
    let (w, h) = {
        let st = state.borrow();
        (st.w, st.h)
    };
    let sc = |v: i32| style::scale(sty.dpi, v);
    let (x, y, after) = match anchor {
        Anchor::Cursor(pt) => {
            let work = work_rect(MonitorFromPoint(*pt, MONITOR_DEFAULTTONEAREST));
            // Mở ngay tại con trỏ; hết chỗ bên phải thì mở về bên trái con trỏ (như menu gốc).
            let x = if pt.x + w > work.right { pt.x - w } else { pt.x };
            let x = x.min(work.right - w).max(work.left);
            let mut y = pt.y - h; // giống TPM_BOTTOMALIGN: đáy menu ngang con trỏ
            if y < work.top {
                y = pt.y;
            }
            if y + h > work.bottom {
                y = work.bottom - h;
            }
            (x, y.max(work.top), HWND_TOPMOST)
        }
        Anchor::Sub { parent, pstate, top, bottom } => {
            let mut pr = RECT::default();
            let _ = GetWindowRect(*parent, &mut pr);
            let mid = pr.top + (top + bottom) / 2;
            let work = work_rect(MonitorFromPoint(POINT { x: pr.right, y: mid }, MONITOR_DEFAULTTONEAREST));
            // Ưu tiên mở sang phải; hết chỗ (hoặc menu cha đã mở sang trái) thì mở sang trái.
            let right_x = pr.right - sc(3);
            let left_x = pr.left - w + sc(3);
            let parent_left = pstate.borrow().leftward;
            let leftward = left_x >= work.left && (parent_left || right_x + w > work.right);
            state.borrow_mut().leftward = leftward;
            let x = if leftward { left_x } else { right_x.min(work.right - w).max(work.left) };
            let mut y = pr.top + *top - sc(PAD_Y);
            if y + h > work.bottom {
                y = work.bottom - h;
            }
            if y < work.top {
                y = work.top;
            }
            (x, y, *parent)
        }
    };
    let _ = SetWindowPos(hwnd, after, x, y, w, h, SWP_NOACTIVATE | SWP_FRAMECHANGED);
    let is_child = matches!(anchor, Anchor::Sub { .. });
    if is_child {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    } else {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        style::force_foreground(hwnd);
    }
    // Đặt lại vật liệu nền sau khi cửa sổ đã hiện (DWM yêu cầu vậy với một số cửa sổ popup).
    let mg = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    let glass = style::apply_backdrop(hwnd, sty.dark, sty.backdrop, mg);
    state.borrow_mut().c = style::colors(sty.dark, glass, sty.backdrop == Backdrop::Acrylic, sty.dpi);
    // Menu con không bao giờ được kích hoạt: ép DWM vẽ vật liệu nền ở trạng thái hoạt động.
    SendMessageW(hwnd, WM_NCACTIVATE, WPARAM(1), LPARAM(0));
    let _ = InvalidateRect(hwnd, None, true);
}

/// Cập nhật mục đang rê theo vị trí con trỏ thực tế (sau khi menu con vừa đóng).
unsafe fn refresh_hover(hwnd: HWND, state: &Rc<RefCell<MenuWin>>) {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = ScreenToClient(hwnd, &mut pt);
    let mut changed = false;
    {
        let mut st = state.borrow_mut();
        let idx = st.hit(pt.x, pt.y).filter(|&i| st.usable(i));
        if idx != st.hover {
            st.hover = idx;
            changed = true;
        }
        st.open_sub = idx.filter(|&i| st.items[i].sub.is_some());
    }
    if changed {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

/// Chạy một cấp menu (menu chính hoặc menu con) trong vòng lặp thông điệp riêng cho tới khi có kết quả.
unsafe fn run_level(items: Rc<Vec<Item>>, sty: Style, level: usize, anchor: Anchor, owner: Option<HWND>) -> Outcome {
    let Some((hwnd, state)) = build_level(items, sty, level, owner) else {
        return Outcome { kind: CANCEL, id: 0 };
    };
    if let Anchor::Sub { pstate, .. } = &anchor {
        pstate.borrow_mut().child = Some(hwnd);
    }
    present(hwnd, &state, &anchor, sty);

    let outcome = 'outer: loop {
        let (done, kind, result, open) = {
            let st = state.borrow();
            (st.done, st.kind, st.result, st.open_sub)
        };
        if done {
            break 'outer Outcome { kind, id: result };
        }
        if let Some(i) = open {
            state.borrow_mut().open_sub = None;
            let sub = state.borrow().items.get(i).and_then(|it| it.sub.clone());
            if let Some(sub) = sub {
                let (top, bottom) = state.borrow().rows.get(i).copied().unwrap_or((0, 0));
                let child = run_level(
                    sub,
                    sty,
                    level + 1,
                    Anchor::Sub { parent: hwnd, pstate: state.clone(), top, bottom },
                    Some(hwnd),
                );
                state.borrow_mut().child = None;
                {
                    let st = state.borrow();
                    if st.done {
                        break 'outer Outcome { kind: st.kind, id: st.result };
                    }
                }
                match child.kind {
                    SELECT => {
                        let mut st = state.borrow_mut();
                        st.result = child.id;
                        st.kind = SELECT;
                        st.done = true;
                        break 'outer Outcome { kind: SELECT, id: child.id };
                    }
                    CANCEL => {
                        let mut st = state.borrow_mut();
                        st.kind = CANCEL;
                        st.done = true;
                        break 'outer Outcome { kind: CANCEL, id: 0 };
                    }
                    _ => {
                        refresh_hover(hwnd, &state);
                        continue;
                    }
                }
            }
            continue;
        }
        let mut msg = MSG::default();
        let r = GetMessageW(&mut msg, None, 0, 0);
        if !r.as_bool() {
            if r.0 == 0 && msg.message == WM_QUIT {
                PostQuitMessage(msg.wParam.0 as i32);
            }
            break 'outer Outcome { kind: CANCEL, id: 0 };
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    };

    // Phòng khi còn menu con sót lại (ví dụ vòng ngoài bị đóng đột ngột).
    let leftover = state.borrow().child;
    if let Some(ch) = leftover {
        let _ = DestroyWindow(ch);
    }
    if let Anchor::Sub { pstate, .. } = &anchor {
        let mut p = pstate.borrow_mut();
        if p.child == Some(hwnd) {
            p.child = None;
        }
    }
    let _ = DestroyWindow(hwnd);
    {
        let st = state.borrow();
        for f in [st.f_body, st.f_icon] {
            if !f.is_invalid() {
                let _ = DeleteObject(f);
            }
        }
    }
    outcome
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);
    let Some(cell) = state_of(hwnd) else {
        let _ = EndPaint(hwnd, &ps);
        return;
    };
    let Some(mut cv) = Canvas::new(w, h) else {
        let _ = EndPaint(hwnd, &ps);
        return;
    };
    {
        let st = cell.borrow();
        let c = st.c;
        let sc = |v: i32| style::scale(st.dpi, v);
        style::paint_backdrop(&mut cv, &c);
        let item_x = sc(PAD_X);
        for (i, it) in st.items.iter().enumerate() {
            let (top, bottom) = st.rows[i];
            if it.sep {
                let y = (top + bottom) / 2;
                let rc_s = RECT { left: item_x + sc(6), top: y, right: w - item_x - sc(6), bottom: y + 1 };
                style::fill_solid(cv.px(), w, rc_s, c.border, 255);
                continue;
            }
            let rc_i = RECT { left: item_x, top, right: w - item_x, bottom };
            if st.hover == Some(i) && !it.disabled {
                let tint = if c.dark { 0xFFFFFF } else { 0x000000 };
                style::fill_round(cv.px(), w, rc_i, sc(4), tint, if c.dark { 26 } else { 16 });
            }
            let (fg, fa) = if it.disabled { (c.dim, 255) } else { (c.text, 255) };
            if it.checked {
                let ck = RECT { left: rc_i.left + sc(2), top, right: rc_i.left + sc(26), bottom };
                let cc = if it.disabled { c.dim } else { c.accent };
                style::draw_text(&mut cv, st.f_icon, "\u{E73E}", ck, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, cc, 255);
            }
            let tail = if it.sub.is_some() { sc(30) } else { sc(12) };
            let trc = RECT { left: rc_i.left + sc(GUTTER), top, right: rc_i.right - tail, bottom };
            style::draw_text(&mut cv, st.f_body, &it.label, trc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS, fg, fa);
            if it.sub.is_some() {
                let arc = RECT { left: rc_i.right - sc(24), top, right: rc_i.right - sc(6), bottom };
                style::draw_text(&mut cv, st.f_icon, "\u{E76C}", arc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, fg, if it.disabled { 150 } else { 255 });
            }
        }
    }
    style::present_canvas(dc, &cv, w, h);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        // Toàn bộ cửa sổ là vùng khách hàng, không có khung / thanh tiêu đề mặc định.
        WM_NCCALCSIZE => {
            if wp.0 != 0 {
                return LRESULT(0);
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_NCACTIVATE => return style::keep_backdrop_active(hwnd),
        // WS_THICKFRAME chỉ để có vật liệu nền và bóng đổ; không cho kéo giãn menu.
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        _ => {}
    }
    let Some(cell) = state_of(hwnd) else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_MOUSEACTIVATE => {
            let child_level = cell.borrow().level > 0;
            if child_level {
                LRESULT(MA_NOACTIVATE as isize)
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_ACTIVATE => {
            let active = (wp.0 & 0xFFFF) != 0;
            let mut post_child: Option<HWND> = None;
            {
                let mut st = cell.borrow_mut();
                if active {
                    st.activated = true;
                } else if st.level == 0 && st.activated && !st.done {
                    // Bấm ra ngoài menu: cửa sổ chính mất quyền kích hoạt → đóng toàn bộ.
                    st.done = true;
                    st.kind = CANCEL;
                    post_child = st.child;
                }
            }
            if let Some(ch) = post_child {
                let _ = PostMessageW(ch, WM_MENU_DISMISS, WPARAM(CANCEL as usize), LPARAM(0));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MENU_DISMISS => {
            let mut st = cell.borrow_mut();
            st.kind = wp.0 as u8;
            st.done = true;
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0x7FFF) as i16 as i32;
            let mut changed = false;
            let mut dismiss_child: Option<HWND> = None;
            {
                let mut st = cell.borrow_mut();
                let idx = st.hit(x, y).filter(|&i| st.usable(i));
                if idx != st.hover {
                    st.hover = idx;
                    changed = true;
                    if let Some(ch) = st.child {
                        dismiss_child = Some(ch);
                    }
                    st.open_sub = match idx {
                        Some(i) if st.items[i].sub.is_some() => Some(i),
                        _ => None,
                    };
                }
            }
            if changed {
                let _ = InvalidateRect(hwnd, None, false);
            }
            if let Some(ch) = dismiss_child {
                // Menu con đang mở sẽ tự đóng (trả về BACK); vòng lặp cấp này sẽ mở menu con mới nếu cần.
                let _ = PostMessageW(ch, WM_MENU_DISMISS, WPARAM(BACK as usize), LPARAM(0));
            }
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut t);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let mut changed = false;
            {
                let mut st = cell.borrow_mut();
                if st.child.is_none() {
                    if st.level > 0 {
                        // A submenu must return control to its parent as soon
                        // as the pointer leaves it; otherwise the nested loop
                        // keeps eating mouse movement over the parent menu.
                        st.kind = BACK;
                        st.done = true;
                    } else if st.hover.is_some() {
                        st.hover = None;
                        changed = true;
                    }
                }
            }
            if changed {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => LRESULT(0),
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0x7FFF) as i16 as i32;
            let mut dismiss_child: Option<HWND> = None;
            {
                let mut st = cell.borrow_mut();
                if let Some(i) = st.hit(x, y).filter(|&i| st.usable(i)) {
                    if st.items[i].sub.is_some() {
                        st.open_sub = Some(i);
                        dismiss_child = st.child;
                    } else {
                        let id = st.items[i].id;
                        if id != 0 {
                            st.result = id;
                            st.kind = SELECT;
                            st.done = true;
                            dismiss_child = st.child;
                        }
                    }
                }
            }
            if let Some(ch) = dismiss_child {
                let _ = PostMessageW(ch, WM_MENU_DISMISS, WPARAM(CANCEL as usize), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let mut inv = false;
            {
                let mut st = cell.borrow_mut();
                // Menu con đang mở vẫn giữ focus ở cửa sổ gốc → chuyển tiếp phím xuống menu con.
                if let Some(ch) = st.child {
                    let _ = PostMessageW(ch, WM_KEYDOWN, wp, lp);
                    return LRESULT(0);
                }
                if vk == VK_ESCAPE.0 {
                    st.kind = CANCEL;
                    st.done = true;
                } else if vk == VK_LEFT.0 {
                    if st.level > 0 {
                        st.kind = BACK;
                        st.done = true;
                    }
                } else if vk == VK_RIGHT.0 {
                    if let Some(i) = st.hover {
                        if st.items[i].sub.is_some() {
                            st.open_sub = Some(i);
                        }
                    }
                } else if vk == VK_UP.0 {
                    if let Some(i) = st.step(st.hover, -1) {
                        st.hover = Some(i);
                        inv = true;
                    }
                } else if vk == VK_DOWN.0 {
                    if let Some(i) = st.step(st.hover, 1) {
                        st.hover = Some(i);
                        inv = true;
                    }
                } else if vk == VK_HOME.0 {
                    if let Some(i) = st.edge(false) {
                        st.hover = Some(i);
                        inv = true;
                    }
                } else if vk == VK_END.0 {
                    if let Some(i) = st.edge(true) {
                        st.hover = Some(i);
                        inv = true;
                    }
                } else if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                    if let Some(i) = st.hover {
                        let it = &st.items[i];
                        if it.sub.is_some() {
                            st.open_sub = Some(i);
                        } else if it.id != 0 && !it.disabled {
                            st.result = it.id;
                            st.kind = SELECT;
                            st.done = true;
                        }
                    }
                }
            }
            if inv {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
