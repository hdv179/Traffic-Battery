//! Chuỗi giao diện tiếng Anh / tiếng Việt.

use crate::config::Lang;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Refresh,
    Display,
    NetSpeed,
    Cpu,
    Memory,
    Gpu,
    Temps,
    Battery,
    OnTaskbar,
    Floating,
    HideFullscreen,
    Adapter,
    AllAdapters,
    Theme,
    ThemeAuto,
    ThemeLight,
    ThemeDark,
    TrayIcons,
    LowAlert,
    Autostart,
    History,
    Language,
    LangAuto,
    Exit,
    Today,
    Month,
    AllTime,
    LowBatteryTitle,
    Mouse,
    Keyboard,
    Headset,
    Pad,
    Charging,
    Asleep,
    Left,
    Download,
    Upload,
    Options,
    TrafficTipTitle,
    MemTipTitle,
}

pub fn resolve(lang: Lang, system_is_vi: bool) -> Lang {
    match lang {
        Lang::Auto => {
            if system_is_vi {
                Lang::Vi
            } else {
                Lang::En
            }
        }
        l => l,
    }
}

pub fn tr(lang: Lang, k: Key) -> &'static str {
    let vi = lang == Lang::Vi;
    use Key::*;
    match (k, vi) {
        (Refresh, false) => "Refresh now",
        (Refresh, true) => "Làm mới ngay",
        (Display, false) => "Display",
        (Display, true) => "Hiển thị",
        (NetSpeed, false) => "Network speed",
        (NetSpeed, true) => "Tốc độ mạng",
        (Cpu, _) => "CPU",
        (Memory, false) => "Memory",
        (Memory, true) => "Bộ nhớ (RAM)",
        (Gpu, _) => "GPU",
        (Temps, false) => "Temperatures",
        (Temps, true) => "Nhiệt độ",
        (Battery, false) => "Device battery",
        (Battery, true) => "Pin thiết bị",
        (OnTaskbar, false) => "On the taskbar",
        (OnTaskbar, true) => "Trên thanh taskbar",
        (Floating, false) => "Floating window",
        (Floating, true) => "Cửa sổ nổi",
        (HideFullscreen, false) => "Hide when fullscreen",
        (HideFullscreen, true) => "Ẩn khi toàn màn hình",
        (Adapter, false) => "Network adapter",
        (Adapter, true) => "Card mạng",
        (AllAdapters, false) => "All adapters",
        (AllAdapters, true) => "Tất cả card mạng",
        (Theme, false) => "Theme",
        (Theme, true) => "Giao diện",
        (ThemeAuto, false) => "Follow Windows",
        (ThemeAuto, true) => "Theo Windows",
        (ThemeLight, false) => "Light",
        (ThemeLight, true) => "Sáng",
        (ThemeDark, false) => "Dark",
        (ThemeDark, true) => "Tối",
        (TrayIcons, false) => "Tray icon per device",
        (TrayIcons, true) => "Icon khay cho từng thiết bị",
        (LowAlert, false) => "Low battery notification",
        (LowAlert, true) => "Thông báo pin yếu",
        (Autostart, false) => "Start with Windows",
        (Autostart, true) => "Khởi động cùng Windows",
        (History, false) => "Traffic history…",
        (History, true) => "Lịch sử lưu lượng…",
        (Language, false) => "Language",
        (Language, true) => "Ngôn ngữ",
        (LangAuto, false) => "Automatic",
        (LangAuto, true) => "Tự động",
        (Exit, false) => "Exit",
        (Exit, true) => "Thoát",
        (Today, false) => "Today",
        (Today, true) => "Hôm nay",
        (Month, false) => "This month",
        (Month, true) => "Tháng này",
        (AllTime, false) => "All recorded",
        (AllTime, true) => "Tổng cộng",
        (LowBatteryTitle, false) => "Low battery",
        (LowBatteryTitle, true) => "Pin yếu",
        (Mouse, false) => "Mouse",
        (Mouse, true) => "Chuột",
        (Keyboard, false) => "Keys",
        (Keyboard, true) => "Phím",
        (Headset, false) => "Headset",
        (Headset, true) => "Tai nghe",
        (Pad, false) => "Pad",
        (Pad, true) => "Tay cầm",
        (Charging, false) => "charging",
        (Charging, true) => "đang sạc",
        (Asleep, false) => "asleep / last known",
        (Asleep, true) => "đang ngủ / giá trị cũ",
        (Left, false) => "left",
        (Left, true) => "còn lại",
        (Options, false) => "Options…",
        (Options, true) => "Tùy chọn…",
        (TrafficTipTitle, false) => "Traffic limit reached",
        (TrafficTipTitle, true) => "Lưu lượng hôm nay vượt mức",
        (MemTipTitle, false) => "High memory usage",
        (MemTipTitle, true) => "Bộ nhớ sử dụng cao",
        (Download, _) => "↓",
        (Upload, _) => "↑",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_follows_system() {
        assert_eq!(resolve(Lang::Auto, true), Lang::Vi);
        assert_eq!(resolve(Lang::Auto, false), Lang::En);
        assert_eq!(resolve(Lang::En, true), Lang::En);
    }
    #[test]
    fn vi_differs() {
        assert_eq!(tr(Lang::Vi, Key::Mouse), "Chuột");
        assert_eq!(tr(Lang::En, Key::Mouse), "Mouse");
    }
}
