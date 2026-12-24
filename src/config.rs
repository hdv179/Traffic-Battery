//! Cấu hình người dùng, lưu JSON trong %APPDATA%\TrafficBattery\config.json.

use crate::runcat::{Runner, SpeedSource};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Auto,
    En,
    Vi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeedUnit {
    Auto,
    Kb,
    Mb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemDisplay {
    Percent,
    Used,
    Available,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DblClick {
    None,
    Options,
    History,
    TaskManager,
}

/// Hiệu ứng nền của cửa sổ Tùy chọn (Windows 11 22H2 trở lên).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backdrop {
    Mica,
    Acrylic,
    None,
}

/// Nhãn hiển thị trước giá trị (giống "Hiển thị văn bản" của TrafficMonitor).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Labels {
    pub up: String,
    pub down: String,
    pub total: String,
    pub cpu: String,
    pub mem: String,
    pub gpu: String,
    pub cpu_temp: String,
    pub gpu_temp: String,
    pub today: String,
    pub month: String,
}

impl Default for Labels {
    fn default() -> Self {
        Labels {
            up: "↑ ".into(),
            down: "↓ ".into(),
            total: "↕ ".into(),
            cpu: "CPU ".into(),
            mem: "RAM ".into(),
            gpu: "GPU ".into(),
            cpu_temp: String::new(),
            gpu_temp: String::new(),
            today: "Today ".into(),
            month: "Month ".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Cửa sổ con của taskbar, nằm bên trái khay hệ thống.
    Taskbar,
    /// Cửa sổ nổi, kéo thả được.
    Floating,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    pub backdrop: Backdrop,
    pub mode: Mode,
    pub show_net: bool,
    pub show_cpu: bool,
    pub show_mem: bool,
    pub show_battery: bool,
    pub show_gpu: bool,
    pub show_temp: bool,
    /// Ẩn widget khi có ứng dụng toàn màn hình / game.
    pub hide_fullscreen: bool,
    pub lang: Lang,
    /// Tên adapter mạng; None = tổng tất cả adapter.
    pub adapter: Option<String>,
    /// Một icon khay cho mỗi thiết bị (số pin vẽ trong icon).
    pub tray_icons: bool,
    /// Thông báo khi pin <= `low_battery`.
    pub low_battery_alert: bool,
    pub low_battery: u8,
    pub float_x: i32,
    pub float_y: i32,

    // ---- mục hiển thị thêm ----
    pub show_total_speed: bool,
    pub show_today: bool,
    pub show_month: bool,
    // ---- định dạng số ----
    pub speed_unit: SpeedUnit,
    /// Gọn: bớt số lẻ, bỏ chữ "B" ở đơn vị.
    pub speed_short: bool,
    pub hide_unit: bool,
    pub hide_percent: bool,
    pub sep_space: bool,
    pub swap_up_down: bool,
    pub mem_display: MemDisplay,
    pub labels: Labels,
    // ---- kiểu chữ / màu / bố cục ----
    pub font_name: String,
    pub font_size: i32,
    pub text_color: Option<u32>,
    pub back_color: Option<u32>,
    /// 1 hoặc 2 hàng.
    pub rows: u8,
    pub item_space: i32,
    /// Thanh trạng thái nhỏ cho CPU / RAM / GPU.
    pub show_bars: bool,
    // ---- cửa sổ nổi ----
    pub opacity: u8,
    pub always_on_top: bool,
    pub lock_pos: bool,
    pub mouse_penetrate: bool,
    // ---- taskbar ----
    /// Đặt widget ở đầu (trái) thanh taskbar thay vì bên trái khay hệ thống.
    pub tbar_left: bool,
    // ---- chung ----
    pub interval_ms: u32,
    pub show_tooltip: bool,
    pub dbl_click: DblClick,
    pub traffic_tip: bool,
    pub traffic_tip_mb: u32,
    pub mem_tip: bool,
    pub mem_tip_pct: u8,
    // ---- RunCat 365 ----
    pub runcat_widget: bool,
    pub runcat_tray: bool,
    pub runcat_runner: Runner,
    pub runcat_custom: Option<String>,
    pub runcat_source: SpeedSource,
    pub runcat_fps_limit: u8,
    pub show_storage: bool,
    pub endless_high_score: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            backdrop: Backdrop::Mica,
            mode: Mode::Taskbar,
            show_net: true,
            show_cpu: true,
            show_mem: true,
            show_battery: true,
            show_gpu: false,
            show_temp: false,
            hide_fullscreen: true,
            lang: Lang::Auto,
            adapter: None,
            tray_icons: false,
            low_battery_alert: true,
            low_battery: 15,
            float_x: 100,
            float_y: 100,
            show_total_speed: false,
            show_today: true,
            show_month: false,
            speed_unit: SpeedUnit::Auto,
            speed_short: false,
            hide_unit: false,
            hide_percent: false,
            sep_space: true,
            swap_up_down: false,
            mem_display: MemDisplay::Percent,
            labels: Labels::default(),
            font_name: "Segoe UI".into(),
            font_size: 13,
            text_color: None,
            back_color: None,
            rows: 1,
            item_space: 12,
            show_bars: false,
            opacity: 230,
            always_on_top: true,
            lock_pos: false,
            mouse_penetrate: false,
            tbar_left: false,
            interval_ms: 1000,
            show_tooltip: true,
            dbl_click: DblClick::Options,
            traffic_tip: false,
            traffic_tip_mb: 1024,
            mem_tip: false,
            mem_tip_pct: 90,
            runcat_widget: true,
            runcat_tray: true,
            runcat_runner: Runner::Cat,
            runcat_custom: None,
            runcat_source: SpeedSource::Cpu,
            runcat_fps_limit: 0,
            show_storage: false,
            endless_high_score: 0,
        }
    }
}

impl Config {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("config.json")
    }

    pub fn load(dir: &Path) -> Config {
        let mut cfg: Config = std::fs::read_to_string(Self::path(dir))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Replace the previous built-in symbols with readable defaults while
        // keeping any labels the user had customized.
        for (label, old, replacement) in [
            (&mut cfg.labels.cpu, "▣ ", "CPU "),
            (&mut cfg.labels.mem, "▤ ", "RAM "),
            (&mut cfg.labels.gpu, "▰ ", "GPU "),
            (&mut cfg.labels.cpu_temp, "♨ ", ""),
            (&mut cfg.labels.gpu_temp, "🌡 ", ""),
            (&mut cfg.labels.today, "◷ ", "Today "),
            (&mut cfg.labels.month, "▦ ", "Month "),
        ] {
            if label == old {
                *label = replacement.into();
            }
        }
        cfg
    }

    pub fn save(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(dir), s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_partial_file() {
        let dir = std::env::temp_dir().join(format!("tb-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Config::load(&dir).low_battery, 15);

        let mut c = Config::default();
        c.theme = Theme::Dark;
        c.adapter = Some("Wi-Fi".into());
        c.save(&dir);
        let l = Config::load(&dir);
        assert_eq!(l.theme, Theme::Dark);
        assert_eq!(l.adapter.as_deref(), Some("Wi-Fi"));

        // File thiếu trường vẫn đọc được nhờ #[serde(default)].
        std::fs::write(Config::path(&dir), r#"{"mode":"floating"}"#).unwrap();
        let p = Config::load(&dir);
        assert_eq!(p.mode, Mode::Floating);
        assert!(p.show_net);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
