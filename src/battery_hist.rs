//! Lịch sử mức pin theo thiết bị -> ước tính thời gian còn lại.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const KEEP_SECS: u64 = 7 * 24 * 3600;

#[derive(Default, Serialize, Deserialize)]
pub struct BatteryHistory {
    /// key thiết bị -> [(unix_secs, percent, charging)]
    pub devices: BTreeMap<String, Vec<(u64, u8, bool)>>,
}

impl BatteryHistory {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("battery_history.json")
    }
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(Self::path(dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(s) = serde_json::to_string(self) {
            let _ = std::fs::write(Self::path(dir), s);
        }
    }

    /// Ghi một mẫu; bỏ mẫu trùng giá trị liền kề trong 10 phút để file không phình.
    pub fn push(&mut self, key: &str, now: u64, percent: u8, charging: bool) {
        let v = self.devices.entry(key.to_string()).or_default();
        if let Some(&(t, p, c)) = v.last() {
            if p == percent && c == charging && now.saturating_sub(t) < 600 {
                return;
            }
        }
        v.push((now, percent, charging));
        v.retain(|&(t, _, _)| now.saturating_sub(t) <= KEEP_SECS);
    }

    /// Số giờ pin còn dùng được, ước tính từ tốc độ tụt trong phiên xả hiện tại.
    /// None nếu đang sạc, chưa đủ dữ liệu, hoặc pin không giảm.
    pub fn hours_left(&self, key: &str) -> Option<f32> {
        let v = self.devices.get(key)?;
        let last = *v.last()?;
        if last.2 {
            return None;
        }
        // Lấy đoạn xả liên tục gần nhất (dừng khi gặp mẫu sạc hoặc pin tăng).
        let mut start = last;
        for &s in v.iter().rev().skip(1) {
            if s.2 || s.1 < start.1 {
                break;
            }
            start = s;
        }
        let dt_h = last.0.saturating_sub(start.0) as f32 / 3600.0;
        let drop = start.1 as f32 - last.1 as f32;
        if dt_h < 0.5 || drop < 2.0 {
            return None;
        }
        let rate = drop / dt_h; // % / giờ
        Some(last.1 as f32 / rate)
    }
}

pub fn format_hours(h: f32) -> String {
    if h >= 48.0 {
        format!("{:.0} d", h / 24.0)
    } else if h >= 1.0 {
        format!("{:.0} h", h)
    } else {
        format!("{:.0} min", h * 60.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_from_discharge_run() {
        let mut h = BatteryHistory::default();
        // 100% -> 90% trong 5 giờ => 2%/giờ => còn 45 giờ
        for i in 0..=10u64 {
            h.push("m", i * 1800, (100 - i) as u8, false);
        }
        let left = h.hours_left("m").unwrap();
        assert!((left - 45.0).abs() < 0.5, "{left}");
    }

    #[test]
    fn none_when_charging_or_flat() {
        let mut h = BatteryHistory::default();
        h.push("m", 0, 50, false);
        h.push("m", 7200, 50, false);
        assert!(h.hours_left("m").is_none());
        h.push("m", 7300, 50, true);
        assert!(h.hours_left("m").is_none());
    }

    #[test]
    fn dedups_and_prunes() {
        let mut h = BatteryHistory::default();
        h.push("m", 0, 80, false);
        h.push("m", 100, 80, false);
        assert_eq!(h.devices["m"].len(), 1);
        h.push("m", KEEP_SECS + 5000, 70, false);
        assert_eq!(h.devices["m"].len(), 1);
    }

    #[test]
    fn formats() {
        assert_eq!(format_hours(0.5), "30 min");
        assert_eq!(format_hours(5.4), "5 h");
        assert_eq!(format_hours(72.0), "3 d");
    }
}
