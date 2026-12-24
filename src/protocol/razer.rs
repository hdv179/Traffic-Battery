//! Razer không dây (VID 0x1532): feature report 90 byte (+ report id 0 = 91 byte).
//!   [0] status  [1] transaction id  [2..3] gói còn lại  [4] protocol  [5] kích thước dữ liệu
//!   [6] command class  [7] command id  [8..87] tham số  [88] crc (xor byte 2..87)  [89] dự trữ
//! Pin: class 07 id 80 -> args[1] = 0..255. Sạc: class 07 id 84 -> args[1] = 1.
//! Trạng thái trả lời: 01 bận, 02 OK, 03 lỗi, 04 timeout (offline), 05 không hỗ trợ.
//! Nguồn: openrazer/openrazer; krisgfx9/Wireless-Device-Battery-Monitor src/drivers/razer.cpp (GPL-3.0).

pub const VID: u16 = 0x1532;
pub const REPORT_LEN: usize = 91;

/// Transaction id dùng để hỏi pin bàn phím theo OpenRazer (0 = không phải bàn phím đã biết).
pub fn keyboard_tid(pid: u16) -> u8 {
    match pid {
        0x025C | 0x0271 | 0x0290 | 0x0296 | 0x02BA | 0x02C9 | 0x02D2 | 0x02D5 => 0x9F,
        0x0258 | 0x0292 | 0x0298 | 0x02B9 | 0x02CD | 0x02D4 | 0x02D7 => 0x1F,
        0x025A => 0x3F,
        _ => 0,
    }
}

/// Các transaction id thử lần lượt cho chuột / thiết bị chưa biết.
pub const PROBE_TIDS: [u8; 5] = [0x1F, 0x3F, 0xFF, 0x08, 0x9F];

pub fn crc(report90: &[u8]) -> u8 {
    report90[2..88].iter().fold(0, |a, &b| a ^ b)
}

/// Frame 91 byte (byte 0 = report id 0) gửi bằng SetFeature.
pub fn request(tid: u8, class: u8, id: u8, size: u8, first_arg: u8) -> [u8; REPORT_LEN] {
    let mut f = [0u8; REPORT_LEN];
    {
        let r = &mut f[1..];
        r[1] = tid;
        r[5] = size;
        r[6] = class;
        r[7] = id;
        r[8] = first_arg;
        r[88] = crc(r);
    }
    f
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Ok([u8; 80]),
    Busy,
    Offline,
    Unsupported,
    /// Trả lời của lệnh khác (hộp thư feature report dùng chung với Synapse) hoặc sai CRC: gửi lại.
    Mismatch,
}

/// `resp`: 91 byte đọc bằng GetFeature (byte 0 = report id).
pub fn parse(resp: &[u8], tid: u8, class: u8, id: u8, size: u8) -> Reply {
    if resp.len() < REPORT_LEN {
        return Reply::Mismatch;
    }
    let a = &resp[1..REPORT_LEN];
    if a[1] != tid || a[2] != 0 || a[3] != 0 || a[4] != 0 || a[5] != size || a[6] != class || a[7] != id || a[88] != crc(a) {
        return Reply::Mismatch;
    }
    match a[0] {
        0x01 => Reply::Busy,
        0x02 => {
            let mut args = [0u8; 80];
            args.copy_from_slice(&a[8..88]);
            Reply::Ok(args)
        }
        0x04 => Reply::Offline,
        0x03 | 0x05 => Reply::Unsupported,
        _ => Reply::Mismatch,
    }
}

pub fn battery_percent(raw: u8) -> u8 {
    (((raw as u32) * 100 + 127) / 255).min(100) as u8
}

const KEYBOARD_PIDS: &[u16] = &[
    0x010D, 0x010E, 0x010F, 0x0111, 0x0113, 0x0118, 0x011A, 0x011B, 0x011C, 0x0201, 0x0202, 0x0203, 0x0204, 0x0205, 0x0207,
    0x0208, 0x0209, 0x020F, 0x0210, 0x0211, 0x0214, 0x0216, 0x0217, 0x021A, 0x021E, 0x021F, 0x0220, 0x0221, 0x0224, 0x0225,
    0x0226, 0x0227, 0x0228, 0x022A, 0x022B, 0x022C, 0x022D, 0x022F, 0x0232, 0x0233, 0x0234, 0x0235, 0x0237, 0x0239, 0x023A,
    0x023B, 0x023F, 0x0240, 0x0241, 0x0243, 0x0244, 0x0245, 0x0246, 0x024A, 0x024B, 0x024C, 0x024D, 0x024E, 0x0252, 0x0253,
    0x0255, 0x0256, 0x0257, 0x0258, 0x0259, 0x025A, 0x025C, 0x025D, 0x025E, 0x0266, 0x0268, 0x0269, 0x026A, 0x026B, 0x026C,
    0x026D, 0x026E, 0x026F, 0x0270, 0x0271, 0x0276, 0x0279, 0x027A, 0x0282, 0x0287, 0x028A, 0x028B, 0x028C, 0x028D, 0x028F,
    0x0290, 0x0292, 0x0293, 0x0294, 0x0295, 0x0296, 0x0298, 0x029D, 0x029E, 0x029F, 0x02A0, 0x02A1, 0x02A2, 0x02A3, 0x02A5,
    0x02A6, 0x02A7, 0x02B0, 0x02B6, 0x02B8, 0x02B9, 0x02BA, 0x02C5, 0x02C6, 0x02C7, 0x02C9, 0x02CD, 0x02CF, 0x02D2, 0x02D4,
    0x02D5, 0x02D7, 0x02E0, 0x02E1, 0x02EA, 0x0A24,
];

const MOUSE_PIDS: &[u16] = &[
    0x0013, 0x0015, 0x0016, 0x001F, 0x0020, 0x0024, 0x0025, 0x0029, 0x002E, 0x002F, 0x0032, 0x0034, 0x0036, 0x0037, 0x0038,
    0x0039, 0x003E, 0x003F, 0x0040, 0x0041, 0x0042, 0x0043, 0x0044, 0x0045, 0x0046, 0x0048, 0x004C, 0x004F, 0x0050, 0x0053,
    0x0054, 0x0059, 0x005A, 0x005B, 0x005C, 0x005E, 0x005F, 0x0060, 0x0062, 0x0064, 0x0065, 0x0067, 0x006A, 0x006B, 0x006C,
    0x006E, 0x006F, 0x0070, 0x0071, 0x0072, 0x0073, 0x0077, 0x0078, 0x007A, 0x007B, 0x007C, 0x007D, 0x0080, 0x0083, 0x0084,
    0x0085, 0x0086, 0x0088, 0x008A, 0x008C, 0x008D, 0x008F, 0x0090, 0x0091, 0x0094, 0x0095, 0x0096, 0x0098, 0x0099, 0x009A,
    0x009C, 0x009E, 0x009F, 0x00A1, 0x00A3, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00AA, 0x00AB, 0x00AF, 0x00B0, 0x00B2, 0x00B3,
    0x00B4, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C7, 0x00C8,
    0x00CB, 0x00CC, 0x00CD, 0x00D0, 0x00D1, 0x00D3, 0x00D4, 0x00D6, 0x00D7, 0x00DA, 0x00DB, 0x00DE, 0x00DF, 0x00E0, 0x00E5,
    0x00E6,
];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum PidKind {
    Keyboard,
    Mouse,
    Unknown,
}

pub fn pid_kind(pid: u16) -> PidKind {
    if KEYBOARD_PIDS.contains(&pid) {
        PidKind::Keyboard
    } else if MOUSE_PIDS.contains(&pid) {
        PidKind::Mouse
    } else {
        PidKind::Unknown
    }
}

pub fn clean_name(name: &str) -> String {
    let mut n = name.to_string();
    for suffix in [" Dongle", " (Wired)", " (Wireless)", " Wireless Receiver", " Receiver", " HyperSpeed Dongle"] {
        if n.len() > suffix.len() && n.ends_with(suffix) {
            n.truncate(n.len() - suffix.len());
        }
    }
    if n.is_empty() {
        "Razer device".into()
    } else {
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply_frame(status: u8, tid: u8, class: u8, id: u8, size: u8, arg1: u8) -> Vec<u8> {
        let mut f = vec![0u8; REPORT_LEN];
        {
            let r = &mut f[1..];
            r[0] = status;
            r[1] = tid;
            r[5] = size;
            r[6] = class;
            r[7] = id;
            r[9] = arg1; // args[1]
            r[88] = crc(r);
        }
        f
    }

    #[test]
    fn request_has_valid_crc() {
        let r = request(0x1F, 0x07, 0x80, 0x02, 0);
        assert_eq!(r[0], 0);
        assert_eq!(&r[2..3], &[0x1F]);
        assert_eq!(r[1 + 5], 0x02);
        assert_eq!(r[1 + 6], 0x07);
        assert_eq!(r[1 + 7], 0x80);
        assert_eq!(r[1 + 88], crc(&r[1..]));
    }

    #[test]
    fn parses_battery_reply() {
        let f = reply_frame(0x02, 0x1F, 0x07, 0x80, 0x02, 255);
        match parse(&f, 0x1F, 0x07, 0x80, 0x02) {
            Reply::Ok(a) => assert_eq!(battery_percent(a[1]), 100),
            o => panic!("{o:?}"),
        }
        assert_eq!(battery_percent(0), 0);
        assert_eq!(battery_percent(128), 50);
    }

    #[test]
    fn status_codes_and_mismatch() {
        assert_eq!(parse(&reply_frame(0x01, 1, 7, 0x80, 2, 0), 1, 7, 0x80, 2), Reply::Busy);
        assert_eq!(parse(&reply_frame(0x04, 1, 7, 0x80, 2, 0), 1, 7, 0x80, 2), Reply::Offline);
        assert_eq!(parse(&reply_frame(0x05, 1, 7, 0x80, 2, 0), 1, 7, 0x80, 2), Reply::Unsupported);
        // sai transaction id / lệnh khác -> gửi lại
        assert_eq!(parse(&reply_frame(0x02, 9, 7, 0x80, 2, 0), 1, 7, 0x80, 2), Reply::Mismatch);
        // sai CRC
        let mut bad = reply_frame(0x02, 1, 7, 0x80, 2, 0);
        bad[1 + 88] ^= 0x55;
        assert_eq!(parse(&bad, 1, 7, 0x80, 2), Reply::Mismatch);
        assert_eq!(parse(&bad[..50], 1, 7, 0x80, 2), Reply::Mismatch);
    }

    #[test]
    fn pid_tables() {
        assert_eq!(pid_kind(0x00A6), PidKind::Mouse);
        assert_eq!(pid_kind(0x02D5), PidKind::Keyboard);
        assert_eq!(pid_kind(0xFFFF), PidKind::Unknown);
        assert_eq!(keyboard_tid(0x02D5), 0x9F);
        assert_eq!(keyboard_tid(0x00A6), 0);
        assert_eq!(clean_name("Razer Viper V2 Pro (Wired)"), "Razer Viper V2 Pro");
        assert_eq!(clean_name(""), "Razer device");
    }
}
