//! Tay cầm Xbox qua XInput: Windows chỉ báo 4 mức (Empty/Low/Medium/Full), không có % thật.

pub const BATTERY_TYPE_DISCONNECTED: u8 = 0;
pub const BATTERY_TYPE_WIRED: u8 = 1;
pub const BATTERY_TYPE_UNKNOWN: u8 = 0xFF;

/// Quy đổi mức XInput sang % ước lượng.
pub fn level_percent(level: u8) -> Option<u8> {
    match level {
        0 => Some(5),   // EMPTY
        1 => Some(25),  // LOW
        2 => Some(60),  // MEDIUM
        3 => Some(100), // FULL
        _ => None,
    }
}

/// Pin có số liệu dùng được (không phải ngắt kết nối / cắm dây / không rõ)?
pub fn is_battery_powered(battery_type: u8) -> bool {
    !matches!(battery_type, BATTERY_TYPE_DISCONNECTED | BATTERY_TYPE_WIRED | BATTERY_TYPE_UNKNOWN)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapping() {
        assert_eq!(level_percent(3), Some(100));
        assert_eq!(level_percent(1), Some(25));
        assert_eq!(level_percent(9), None);
        assert!(is_battery_powered(2) && is_battery_powered(3));
        assert!(!is_battery_powered(0) && !is_battery_powered(1) && !is_battery_powered(0xFF));
    }
}
