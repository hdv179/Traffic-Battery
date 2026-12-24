//! AULA SC580 / SC580X: giao thức vendor HID (cáp 088D:062E, dongle 2.4G 089D:062F).
//!
//! Collection vendor: usage page 0xFF02, usage 0x0000, report 33 byte (report id 0 + 32 byte payload).
//! payload: [0] lệnh, [1] trạng thái (0 ở request), [2] số gói (01), [3] độ dài dữ liệu,
//! [4..31] dữ liệu, [31] = tổng byte 4..31.
//! Lệnh 0x30 (GetDeviceInfo, chỉ đọc). Trạng thái trả lời: 0 OK, 1 bận (gửi lại sau 300 ms),
//! 2 chuột offline (ngủ / ngoài tầm dongle), 3 lỗi dữ liệu (gửi lại).
//! Dữ liệu OK (tính từ byte 4): [8] trạng thái sạc (0 pin, 1 đang sạc, 2 đầy), [9] mức pin 0..100,
//! [10] cờ online.
//! Nguồn giao thức: github.com/Crucialjun/omarchy-aula-SC580 (MIT) và
//! krisgfx9/Wireless-Device-Battery-Monitor (src/drivers/aula.cpp, GPL-3.0).

pub const VID_CABLE: u16 = 0x088D;
pub const PID_CABLE: u16 = 0x062E;
pub const VID_RECEIVER: u16 = 0x089D;
pub const PID_RECEIVER: u16 = 0x062F;

pub const CMD_GET_INFO: u8 = 0x30;

/// Frame 33 byte (report id 0 + payload 32 byte) hỏi thông tin thiết bị.
pub fn request() -> [u8; 33] {
    let mut r = [0u8; 33];
    r[1] = CMD_GET_INFO;
    r[3] = 0x01;
    r
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    /// 27 byte dữ liệu (payload[4..31]).
    Ok([u8; 27]),
    Offline,
    Busy,
    DataError,
    /// Reply của lệnh khác (dongle có thể trả lời lệnh trước) hoặc notification đẩy (D1/D2).
    Foreign,
    /// Frame OK nhưng checksum sai.
    BadChecksum,
}

fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0u8, |a, &x| a.wrapping_add(x))
}

/// `payload` là 32 byte (đã bỏ report id 0).
pub fn classify(payload: &[u8]) -> Reply {
    if payload.len() < 32 {
        return Reply::Foreign;
    }
    if payload[0] == 0xD1 || payload[0] == 0xD2 || payload[0] != CMD_GET_INFO {
        return Reply::Foreign;
    }
    match payload[1] {
        0 => {
            if payload[31] != sum(&payload[4..31]) {
                return Reply::BadChecksum;
            }
            let mut d = [0u8; 27];
            d.copy_from_slice(&payload[4..31]);
            Reply::Ok(d)
        }
        1 => Reply::Busy,
        2 => Reply::Offline,
        _ => Reply::DataError,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reading {
    /// Chuột ngủ / offline: giữ giá trị cũ, hiển thị mờ.
    Offline,
    /// Đang sạc: mức pin không đáng tin (chuột báo cố định 100) -> để trống.
    Charging,
    Level(u8),
    /// Dữ liệu không hợp lệ (mức > 100): bỏ qua.
    Invalid,
}

pub fn interpret(data: &[u8; 27]) -> Reading {
    let offline = data[10] == 0;
    if offline {
        return Reading::Offline;
    }
    if data[9] > 100 {
        return Reading::Invalid;
    }
    if data[8] == 1 {
        Reading::Charging
    } else {
        Reading::Level(data[9])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(status: u8, charge: u8, level: u8, online: u8) -> [u8; 32] {
        let mut p = [0u8; 32];
        p[0] = CMD_GET_INFO;
        p[1] = status;
        p[2] = 1;
        p[3] = 27;
        p[4 + 8] = charge;
        p[4 + 9] = level;
        p[4 + 10] = online;
        p[31] = sum(&p[4..31]);
        p
    }

    #[test]
    fn request_layout() {
        let r = request();
        assert_eq!(r.len(), 33);
        assert_eq!(&r[..4], &[0, 0x30, 0, 1]);
        assert!(r[4..].iter().all(|&b| b == 0));
    }

    #[test]
    fn ok_level() {
        match classify(&frame(0, 0, 73, 1)) {
            Reply::Ok(d) => assert_eq!(interpret(&d), Reading::Level(73)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn charging_has_no_level() {
        match classify(&frame(0, 1, 100, 1)) {
            Reply::Ok(d) => assert_eq!(interpret(&d), Reading::Charging),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn full_keeps_100() {
        match classify(&frame(0, 2, 100, 1)) {
            Reply::Ok(d) => assert_eq!(interpret(&d), Reading::Level(100)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn offline_and_status_codes() {
        assert_eq!(classify(&frame(2, 0, 0, 0)), Reply::Offline);
        assert_eq!(classify(&frame(1, 0, 0, 0)), Reply::Busy);
        assert_eq!(classify(&frame(3, 0, 0, 0)), Reply::DataError);
        match classify(&frame(0, 0, 50, 0)) {
            Reply::Ok(d) => assert_eq!(interpret(&d), Reading::Offline),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn rejects_bad_checksum_and_foreign() {
        let mut f = frame(0, 0, 50, 1);
        f[31] ^= 0xFF;
        assert_eq!(classify(&f), Reply::BadChecksum);
        let mut d1 = [0u8; 32];
        d1[0] = 0xD1;
        assert_eq!(classify(&d1), Reply::Foreign);
        let mut other = frame(0, 0, 50, 1);
        other[0] = 0x31;
        assert_eq!(classify(&other), Reply::Foreign);
    }

    #[test]
    fn invalid_level() {
        match classify(&frame(0, 0, 200, 1)) {
            Reply::Ok(d) => assert_eq!(interpret(&d), Reading::Invalid),
            other => panic!("{other:?}"),
        }
    }
}
