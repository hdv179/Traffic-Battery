//! Tốc độ mạng / CPU / RAM và lịch sử lưu lượng theo ngày.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;
use sysinfo::{Components, Networks, System};

#[derive(Clone, Copy, Default, Debug)]
pub struct Sample {
    pub down_bps: f64,
    pub up_bps: f64,
    /// Byte nhận / gửi kể từ lần lấy mẫu trước.
    pub rx_delta: u64,
    pub tx_delta: u64,
    pub cpu: f32,
    pub mem_pct: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    /// Các giá trị sau do lớp phần cứng điền (None = không đọc được).
    pub gpu: Option<f32>,
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
}

pub struct Sampler {
    sys: System,
    nets: Networks,
    comps: Option<Components>,
    last: Instant,
}

impl Sampler {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu();
        Self { sys, nets: Networks::new_with_refreshed_list(), comps: None, last: Instant::now() }
    }

    /// Nhiệt độ CPU (°C) nếu hệ thống cung cấp (WMI thermal zone / sensor). None nếu không có.
    pub fn cpu_temp(&mut self) -> Option<f32> {
        let comps = self.comps.get_or_insert_with(Components::new_with_refreshed_list);
        comps.refresh();
        pick_cpu_temp(comps.iter().map(|c| (c.label().to_string(), c.temperature())))
    }

    pub fn adapters(&mut self) -> Vec<String> {
        self.nets.refresh_list();
        let mut v: Vec<String> = self.nets.iter().map(|(n, _)| n.clone()).collect();
        v.sort();
        v
    }

    /// `adapter`: None = cộng tất cả adapter.
    pub fn sample(&mut self, adapter: Option<&str>) -> Sample {
        let dt = self.last.elapsed().as_secs_f64().max(0.001);
        self.last = Instant::now();
        self.sys.refresh_cpu();
        self.sys.refresh_memory();
        self.nets.refresh();

        let (mut rx, mut tx) = (0u64, 0u64);
        for (name, n) in &self.nets {
            if adapter.map_or(true, |a| a == name) {
                rx += n.received();
                tx += n.transmitted();
            }
        }
        Sample {
            down_bps: rx as f64 / dt,
            up_bps: tx as f64 / dt,
            rx_delta: rx,
            tx_delta: tx,
            cpu: self.sys.global_cpu_info().cpu_usage(),
            mem_pct: self.sys.used_memory() as f32 / self.sys.total_memory().max(1) as f32 * 100.0,
            mem_used: self.sys.used_memory(),
            mem_total: self.sys.total_memory(),
            gpu: None,
            cpu_temp: None,
            gpu_temp: None,
        }
    }
}

/// Chọn nhiệt độ CPU từ danh sách (nhãn, °C): ưu tiên nhãn có cpu/core/package/thermal.
pub fn pick_cpu_temp(list: impl Iterator<Item = (String, f32)>) -> Option<f32> {
    let all: Vec<(String, f32)> = list.filter(|(_, t)| t.is_finite() && *t > 0.0 && *t < 130.0).collect();
    let pref = ["cpu", "core", "package", "tctl", "thermal", "tz"];
    all.iter()
        .filter(|(l, _)| pref.iter().any(|p| l.to_lowercase().contains(p)))
        .map(|(_, t)| *t)
        .fold(None, |a: Option<f32>, t| Some(a.map_or(t, |x| x.max(t))))
        .or_else(|| all.first().map(|(_, t)| *t))
}

/// Tổng lưu lượng theo ngày, khoá "YYYY-MM-DD" -> (nhận, gửi).
#[derive(Default, Serialize, Deserialize)]
pub struct History {
    pub days: BTreeMap<String, (u64, u64)>,
}

impl History {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("history.json")
    }

    pub fn load(dir: &Path) -> History {
        std::fs::read_to_string(Self::path(dir))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(s) = serde_json::to_string(self) {
            let _ = std::fs::write(Self::path(dir), s);
        }
    }

    pub fn add(&mut self, day: &str, rx: u64, tx: u64) {
        let e = self.days.entry(day.to_string()).or_insert((0, 0));
        e.0 += rx;
        e.1 += tx;
        // Giữ tối đa 400 ngày gần nhất.
        while self.days.len() > 400 {
            let first = self.days.keys().next().cloned();
            if let Some(k) = first {
                self.days.remove(&k);
            }
        }
    }

    pub fn day(&self, day: &str) -> (u64, u64) {
        self.days.get(day).copied().unwrap_or((0, 0))
    }

    /// Tổng các ngày có khoá bắt đầu bằng `prefix` (vd "2026-12" = cả tháng).
    pub fn sum_prefix(&self, prefix: &str) -> (u64, u64) {
        self.days
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .fold((0, 0), |a, (_, v)| (a.0 + v.0, a.1 + v.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_and_prunes() {
        let mut h = History::default();
        h.add("2026-12-14", 100, 10);
        h.add("2026-12-14", 50, 5);
        h.add("2026-12-15", 1, 2);
        assert_eq!(h.day("2026-12-14"), (150, 15));
        assert_eq!(h.sum_prefix("2026-12"), (151, 17));
        assert_eq!(h.day("2025-01-01"), (0, 0));
        for i in 0..500 {
            h.add(&format!("2024-{:04}", i), 1, 1);
        }
        assert!(h.days.len() <= 400);
    }

    #[test]
    fn picks_cpu_temp() {
        let v = vec![("nvme".to_string(), 40.0), ("CPU Package".to_string(), 55.0), ("Core 1".to_string(), 60.0)];
        assert_eq!(pick_cpu_temp(v.into_iter()), Some(60.0));
        assert_eq!(pick_cpu_temp(vec![("x".to_string(), 33.0)].into_iter()), Some(33.0));
        assert_eq!(pick_cpu_temp(vec![("cpu".to_string(), 0.0), ("cpu".to_string(), f32::NAN)].into_iter()), None);
    }

    #[test]
    fn persists() {
        let dir = std::env::temp_dir().join(format!("tb-hist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut h = History::default();
        h.add("2026-12-15", 7, 9);
        h.save(&dir);
        assert_eq!(History::load(&dir).day("2026-12-15"), (7, 9));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sampler_runs() {
        let mut s = Sampler::new();
        let _ = s.adapters();
        let x = s.sample(None);
        assert!(x.mem_pct >= 0.0 && x.mem_pct <= 100.0);
    }
}
