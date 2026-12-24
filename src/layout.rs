//! Dựng các mục hiển thị (đoạn chữ + màu) từ cấu hình, số liệu và thiết bị.

use crate::battery_hist::format_hours;
use crate::config::{Config, Lang, MemDisplay};
use crate::i18n::{tr, Key};
use crate::fmt;
use crate::model::{Kind, Shown};
use crate::traffic::Sample;

#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub text: String,
    /// 0xRRGGBB
    pub color: u32,
    /// Vẽ bằng font Segoe UI Symbol (cho ký tự như ⚡).
    pub symbol: bool,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub text: u32,
    pub dim: u32,
    pub low: u32,
    pub warn: u32,
    pub charge: u32,
    pub up: u32,
    pub down: u32,
    pub cpu: u32,
    pub gpu: u32,
    pub memory: u32,
    pub storage: u32,
    /// Nền khi ở chế độ cửa sổ nổi.
    pub bg: u32,
    /// Viền tinh tế cho cửa sổ nổi.
    pub border: u32,
}

impl Palette {
    /// Bảng màu có áp dụng màu chữ / màu nền người dùng đặt.
    pub fn with_cfg(dark: bool, cfg: &Config) -> Self {
        let mut p = Palette::new(dark);
        if let Some(c) = cfg.text_color {
            p.text = c;
        }
        if let Some(c) = cfg.back_color {
            p.bg = c;
        }
        p
    }

    pub fn new(dark: bool) -> Self {
        if dark {
            Palette {
                text: 0xF4F6FA,
                dim: 0x9CA3AF,
                low: 0xFF5A5A,
                warn: 0xFBBF24,
                charge: 0x60A5FA,
                up: 0xF59E0B,
                down: 0x38BDF8,
                cpu: 0x38BDF8,
                gpu: 0x4ADE80,
                memory: 0xF59E0B,
                storage: 0xC084FC,
                bg: 0x1C1E24,
                border: 0x343844,
            }
        } else {
            Palette {
                text: 0x18181B,
                dim: 0x64748B,
                low: 0xDC2626,
                warn: 0xD97706,
                charge: 0x0284C7,
                up: 0xD97706,
                down: 0x0284C7,
                cpu: 0x0284C7,
                gpu: 0x16A34A,
                memory: 0xD97706,
                storage: 0x9333EA,
                bg: 0xF8FAFC,
                border: 0xCBD5E1,
            }
        }
    }
}

pub fn kind_label(kind: Kind, name: &str, lang: Lang) -> String {
    match kind {
        Kind::Mouse => tr(lang, Key::Mouse).into(),
        Kind::Keyboard => tr(lang, Key::Keyboard).into(),
        Kind::Headset => tr(lang, Key::Headset).into(),
        Kind::Controller => tr(lang, Key::Pad).into(),
        Kind::Other => name.chars().take(10).collect(),
    }
}

fn seg(text: impl Into<String>, color: u32) -> Seg {
    Seg { text: text.into(), color, symbol: false }
}

/// Định danh mục hiển thị (dùng để ghép với bố cục skin TrafficMonitor).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    Up,
    Down,
    Total,
    Cpu,
    Mem,
    Gpu,
    CpuTemp,
    GpuTemp,
    Today,
    Month,
    Storage,
    Device,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: Id,
    pub segs: Vec<Seg>,
    /// Tỉ lệ 0..1 cho thanh trạng thái (CPU / RAM / GPU).
    pub bar: Option<f32>,
}

/// Dữ liệu ngoài số mẫu: lưu lượng hôm nay / tháng (nhận, gửi) và ổ đĩa chính.
#[derive(Clone, Copy, Default)]
pub struct Traffic {
    pub today: (u64, u64),
    pub month: (u64, u64),
    pub storage_used: u64,
    pub storage_total: u64,
}

fn pct(v: f32, hide: bool) -> String {
    if hide {
        format!("{:.0}", v)
    } else {
        format!("{:.0}%", v)
    }
}

pub fn items(cfg: &Config, s: &Sample, t: &Traffic, devices: &[Shown], p: &Palette, low_threshold: u8, lang: Lang) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let lb = &cfg.labels;
    let sp = |bps: f64| fmt::speed_opts(bps, cfg.speed_unit, cfg.speed_short, cfg.hide_unit, cfg.sep_space);
    let push_kv = |out: &mut Vec<Item>, id: Id, label: &str, lcol: u32, val: String, vcol: u32, bar: Option<f32>| {
        let mut segs = Vec::with_capacity(2);
        if !label.is_empty() {
            segs.push(seg(label, lcol));
        }
        segs.push(seg(val, vcol));
        out.push(Item { id, segs, bar: if cfg.show_bars { bar } else { None } });
    };
    let load_col = |v: f32| {
        if v >= 85.0 {
            p.low
        } else if v >= 70.0 {
            p.warn
        } else {
            p.text
        }
    };

    if cfg.show_net {
        let up = (Id::Up, lb.up.as_str(), p.up, sp(s.up_bps));
        let down = (Id::Down, lb.down.as_str(), p.down, sp(s.down_bps));
        let (a, b) = if cfg.swap_up_down { (down, up) } else { (up, down) };
        push_kv(&mut out, a.0, a.1, a.2, a.3, p.text, None);
        push_kv(&mut out, b.0, b.1, b.2, b.3, p.text, None);
    }
    if cfg.show_total_speed {
        push_kv(&mut out, Id::Total, &lb.total, p.dim, sp(s.up_bps + s.down_bps), p.text, None);
    }
    // Keep traffic totals beside the network speed readings.
    if cfg.show_today {
        push_kv(&mut out, Id::Today, &lb.today, p.warn, fmt::bytes(t.today.0 + t.today.1), p.text, None);
    }
    if cfg.show_month {
        push_kv(&mut out, Id::Month, &lb.month, p.dim, fmt::bytes(t.month.0 + t.month.1), p.text, None);
    }
    // Keep each processor's load and temperature in one compact item.
    if cfg.show_cpu {
        let mut segs = vec![seg(&lb.cpu, p.cpu), seg(pct(s.cpu, cfg.hide_percent), load_col(s.cpu))];
        if cfg.show_temp {
            segs.push(seg(" ", p.dim));
            segs.push(seg(s.cpu_temp.map_or_else(|| "--°C".into(), |c| format!("{c:.0}°C")), s.cpu_temp.map_or(p.dim, load_col)));
        }
        out.push(Item { id: Id::Cpu, segs, bar: if cfg.show_bars { Some(s.cpu / 100.0) } else { None } });
    } else if cfg.show_temp {
        if let Some(c) = s.cpu_temp {
            push_kv(&mut out, Id::CpuTemp, &lb.cpu, p.cpu, format!("{:.0}°C", c), load_col(c), None);
        }
    }
    if cfg.show_gpu {
        if let Some(g) = s.gpu {
            let mut segs = vec![seg(&lb.gpu, p.gpu), seg(pct(g, cfg.hide_percent), load_col(g))];
            if cfg.show_temp {
                segs.push(seg(" ", p.dim));
                segs.push(seg(s.gpu_temp.map_or_else(|| "--°C".into(), |c| format!("{c:.0}°C",)), s.gpu_temp.map_or(p.dim, load_col)));
            }
            out.push(Item { id: Id::Gpu, segs, bar: if cfg.show_bars { Some(g / 100.0) } else { None } });
        } else if cfg.show_temp {
            if let Some(c) = s.gpu_temp {
                push_kv(&mut out, Id::GpuTemp, &lb.gpu, p.gpu, format!("{:.0}°C", c), load_col(c), None);
            }
        }
    } else if cfg.show_temp {
        if let Some(c) = s.gpu_temp {
            push_kv(&mut out, Id::GpuTemp, &lb.gpu, p.gpu, format!("{:.0}°C", c), load_col(c), None);
        }
    }
    if cfg.show_mem {
        let v = match cfg.mem_display {
            MemDisplay::Percent => pct(s.mem_pct, cfg.hide_percent),
            MemDisplay::Used => fmt::bytes(s.mem_used),
            MemDisplay::Available => fmt::bytes(s.mem_total.saturating_sub(s.mem_used)),
        };
        push_kv(&mut out, Id::Mem, &lb.mem, p.memory, v, load_col(s.mem_pct), Some(s.mem_pct / 100.0));
    }
    if cfg.show_storage && t.storage_total > 0 {
        let frac = t.storage_used as f32 / t.storage_total as f32;
        let pct_val = (frac * 100.0).clamp(0.0, 100.0);
        let lbl = if lang == Lang::Vi { "Ổ đĩa " } else { "Disk " };
        push_kv(&mut out, Id::Storage, lbl, p.storage, pct(pct_val, cfg.hide_percent), load_col(pct_val), Some(frac));
    }
    if cfg.show_battery {
        for d in devices {
            if d.percent.is_none() && !d.charging {
                continue;
            }
            let mut v = vec![seg(format!("{} ", kind_label(d.kind, &d.name, lang)), if d.stale { p.dim } else { p.text })];
            if let Some(pc) = d.percent {
                let color = if pc <= low_threshold && !d.charging {
                    p.low
                } else if d.stale {
                    p.dim
                } else {
                    p.text
                };
                v.push(seg(format!("{}%", pc), color));
            } else {
                v.push(seg("--%", p.dim));
            }
            if d.charging {
                v.push(Seg { text: " ⚡".into(), color: p.charge, symbol: true });
            }
            out.push(Item { id: Id::Device, segs: v, bar: None });
        }
    }
    out
}

/// Tooltip cho icon khay / dòng thiết bị.
pub fn tray_tip(d: &Shown, lang: Lang, hours_left: Option<f32>) -> String {
    let lvl = d.percent.map_or("--".to_string(), |p| format!("{p}%"));
    let mut s = format!("{}: {}", d.name, lvl);
    if d.charging {
        s.push_str(&format!(" ({})", tr(lang, Key::Charging)));
    }
    if d.stale {
        s.push_str(&format!(" ({})", tr(lang, Key::Asleep)));
    }
    if let Some(h) = hours_left {
        s.push_str(&format!(" – ~{} {}", format_hours(h), tr(lang, Key::Left)));
    }
    if !d.via.is_empty() {
        s.push_str(&format!(" – {}", d.via));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(p: Option<u8>, charging: bool, stale: bool) -> Shown {
        Shown { key: "k".into(), name: "AULA SC580".into(), kind: Kind::Mouse, via: "BLE".into(), percent: p, charging, stale }
    }

    fn texts(it: &[Item]) -> Vec<String> {
        it.iter().map(|i| i.segs.iter().map(|s| s.text.clone()).collect::<String>()).collect()
    }

    fn base() -> Config {
        let mut c = Config::default();
        c.show_today = false;
        c
    }

    #[test]
    fn builds_items_in_order() {
        let cfg = base();
        let pal = Palette::new(true);
        let s = Sample { down_bps: 2048.0, up_bps: 512.0, cpu: 12.4, mem_pct: 45.6, ..Default::default() };
        let it = items(&cfg, &s, &Traffic::default(), &[dev(Some(93), false, false)], &pal, 15, Lang::En);
        assert_eq!(texts(&it), vec!["↑ 512 B/s", "↓ 2.00 KB/s", "CPU 12%", "RAM 46%", "Mouse 93%"]);
    }

    #[test]
    fn traffic_items_labels_and_options() {
        let mut cfg = base();
        cfg.show_today = true;
        cfg.show_month = true;
        cfg.show_total_speed = true;
        cfg.swap_up_down = true;
        cfg.hide_percent = true;
        cfg.labels.today = "Hôm nay ".into();
        let t = Traffic { today: (1024 * 1024, 1024 * 1024), month: (5 * 1024 * 1024, 0), ..Default::default() };
        let s = Sample { down_bps: 1024.0, up_bps: 1024.0, cpu: 10.0, mem_pct: 50.0, ..Default::default() };
        let it = items(&cfg, &s, &t, &[], &Palette::new(true), 15, Lang::En);
        let x = texts(&it);
        assert_eq!(x[0], "↓ 1.00 KB/s"); // đổi chỗ
        assert!(x.contains(&"↕ 2.00 KB/s".to_string()));
        assert!(x.contains(&"CPU 10".to_string()));
        assert!(x.contains(&"Hôm nay 2.00 MB".to_string()));
        assert!(x.contains(&"Month 5.00 MB".to_string()));
    }

    #[test]
    fn memory_display_modes() {
        let mut cfg = base();
        cfg.show_net = false;
        cfg.show_cpu = false;
        let s = Sample { mem_pct: 25.0, mem_used: 2 * 1024 * 1024 * 1024, mem_total: 8 * 1024 * 1024 * 1024, ..Default::default() };
        let pal = Palette::new(true);
        cfg.mem_display = MemDisplay::Used;
        assert_eq!(texts(&items(&cfg, &s, &Traffic::default(), &[], &pal, 15, Lang::En)), vec!["RAM 2.00 GB"]);
        cfg.mem_display = MemDisplay::Available;
        assert_eq!(texts(&items(&cfg, &s, &Traffic::default(), &[], &pal, 15, Lang::En)), vec!["RAM 6.00 GB"]);
    }

    #[test]
    fn bars_only_when_enabled() {
        let mut cfg = base();
        let s = Sample { cpu: 50.0, mem_pct: 20.0, ..Default::default() };
        let pal = Palette::new(true);
        assert!(items(&cfg, &s, &Traffic::default(), &[], &pal, 15, Lang::En).iter().all(|i| i.bar.is_none()));
        cfg.show_bars = true;
        let it = items(&cfg, &s, &Traffic::default(), &[], &pal, 15, Lang::En);
        assert_eq!(it.iter().find(|i| i.id == Id::Cpu).unwrap().bar, Some(0.5));
    }

    #[test]
    fn low_charging_stale_colours() {
        let cfg = base();
        let pal = Palette::new(false);
        let s = Sample::default();
        let t = Traffic::default();
        let low = items(&cfg, &s, &t, &[dev(Some(10), false, false)], &pal, 15, Lang::En);
        assert_eq!(low.last().unwrap().segs[1].color, pal.low);
        let ch = items(&cfg, &s, &t, &[dev(Some(10), true, false)], &pal, 15, Lang::En);
        let last = ch.last().unwrap();
        assert_eq!(last.segs[1].color, pal.text);
        assert!(last.segs[2].symbol && last.segs[2].color == pal.charge);
        let stale = items(&cfg, &s, &t, &[dev(Some(80), false, true)], &pal, 15, Lang::En);
        assert_eq!(stale.last().unwrap().segs[1].color, pal.dim);
        let unknown = items(&cfg, &s, &t, &[dev(None, false, true)], &pal, 15, Lang::En);
        assert_eq!(unknown.len(), 4);
    }

    #[test]
    fn gpu_and_temps_only_when_available() {
        let mut cfg = base();
        cfg.show_net = false;
        cfg.show_cpu = false;
        cfg.show_mem = false;
        cfg.show_battery = false;
        cfg.show_gpu = true;
        cfg.show_temp = true;
        let pal = Palette::new(true);
        let t = Traffic::default();
        assert!(items(&cfg, &Sample::default(), &t, &[], &pal, 15, Lang::En).is_empty());
        let s = Sample { gpu: Some(33.0), cpu_temp: Some(51.2), gpu_temp: Some(60.0), ..Default::default() };
        assert_eq!(texts(&items(&cfg, &s, &t, &[], &pal, 15, Lang::En)), vec!["GPU 33%", "CPU 51°C", "GPU 60°C"]);
    }

    #[test]
    fn vietnamese_label_and_tip() {
        let cfg = base();
        let it = items(&cfg, &Sample::default(), &Traffic::default(), &[dev(Some(50), false, false)], &Palette::new(true), 15, Lang::Vi);
        assert_eq!(it.last().unwrap().segs[0].text, "Chuột ");
        let tip = tray_tip(&dev(Some(50), true, false), Lang::Vi, Some(30.0));
        assert!(tip.contains("đang sạc") && tip.contains("30 h còn lại"));
    }

    #[test]
    fn user_colors_override_palette() {
        let mut cfg = Config::default();
        cfg.text_color = Some(0x123456);
        cfg.back_color = Some(0x654321);
        let p = Palette::with_cfg(true, &cfg);
        assert_eq!((p.text, p.bg), (0x123456, 0x654321));
    }
}
