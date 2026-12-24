//! Tập hợp driver pin. Mỗi driver trả về danh sách `DeviceStatus`.

use crate::model::{DeviceStatus, Kind};
use crate::protocol::razer::{self, PidKind};
use crate::protocol::sc580::{self, Reading, Reply};
use crate::protocol::xinput;
use crate::win::{ble, hid, util};

/// AULA SC580 qua dongle 2.4G hoặc cáp USB.
fn poll_sc580(colls: &[hid::Coll]) -> Option<DeviceStatus> {
    for (vid, pid, via) in [
        (sc580::VID_CABLE, sc580::PID_CABLE, "USB cable"),
        (sc580::VID_RECEIVER, sc580::PID_RECEIVER, "2.4 GHz receiver"),
    ] {
        for c in colls.iter().filter(|c| {
            c.vid == vid && c.pid == pid && c.usage_page == 0xFF02 && c.usage == 0 && c.out_len >= 33 && c.in_len >= 33
        }) {
            let Some(dev) = hid::Dev::open(c) else { continue };
            let Some(reading) = read_sc580(&dev) else { continue };
            let mut s = DeviceStatus::new("aula:sc580", "AULA SC580", Kind::Mouse, via);
            match reading {
                Reading::Offline => s.asleep = true,
                Reading::Charging => s.charging = true,
                Reading::Level(p) => s.percent = Some(p),
                Reading::Invalid => continue,
            }
            return Some(s);
        }
    }
    None
}

/// Gửi 30 00 01 ... và chờ reply OK, gửi lại khi bận / reply cũ, trong tối đa 1 giây.
fn read_sc580(dev: &hid::Dev) -> Option<Reading> {
    const DEADLINE_MS: u64 = 1000;
    const RESEND_MS: u64 = 250;
    let req = sc580::request();
    let end = util::tick() + DEADLINE_MS;
    dev.flush();
    while util::tick() < end {
        if !dev.write(&req, 150) {
            return None;
        }
        let resend_at = util::tick() + RESEND_MS;
        'wait: loop {
            let now = util::tick();
            let wait = resend_at.min(end).saturating_sub(now);
            if wait == 0 {
                break;
            }
            let Some(p) = dev.read(wait as u32) else { continue };
            match sc580::classify(&p) {
                Reply::Ok(d) => return Some(sc580::interpret(&d)),
                Reply::Offline => return Some(Reading::Offline),
                Reply::Busy => {
                    std::thread::sleep(std::time::Duration::from_millis(300.min(end.saturating_sub(util::tick()))));
                    break 'wait;
                }
                Reply::DataError | Reply::Foreign => break 'wait,
                Reply::BadChecksum => continue,
            }
        }
    }
    None
}

/// Một lệnh Razer: gửi SetFeature, đọc GetFeature, thử lại khi bận / sai hộp thư.
fn razer_command(d: &hid::FeatureDev, kb_tid: bool, tid: u8, class: u8, id: u8, size: u8) -> razer::Reply {
    let req = razer::request(tid, class, id, size, 0);
    let mut send = true;
    let mut last = razer::Reply::Mismatch;
    for attempt in 0..8 {
        if send && !d.set_feature(&req) {
            return razer::Reply::Mismatch;
        }
        std::thread::sleep(std::time::Duration::from_millis(if kb_tid { 5 } else if attempt == 0 { 15 } else { 40 }));
        send = true;
        let Some(resp) = d.get_feature(0, razer::REPORT_LEN) else { continue };
        match razer::parse(&resp, tid, class, id, size) {
            razer::Reply::Busy => send = false,
            razer::Reply::Mismatch => {}
            razer::Reply::Offline => last = razer::Reply::Offline, // thử lại: timeout thoáng qua
            r => return r,
        }
    }
    last
}

/// Chuột / bàn phím Razer không dây (cáp, dongle riêng). Chưa hỗ trợ dongle đa thiết bị HyperSpeed (slot list).
fn poll_razer(colls: &[hid::Coll]) -> Vec<DeviceStatus> {
    let mut out: Vec<DeviceStatus> = Vec::new();
    let mut done_pids: Vec<u16> = Vec::new();
    for c in colls.iter().filter(|c| c.vid == razer::VID && c.feat_len as usize == razer::REPORT_LEN) {
        if done_pids.contains(&c.pid) {
            continue;
        }
        let Some(d) = hid::FeatureDev::open(c) else { continue };
        let kb = razer::keyboard_tid(c.pid);
        let tids: Vec<u8> = if kb != 0 { vec![kb] } else { razer::PROBE_TIDS.to_vec() };
        let mut found: Option<(u8, [u8; 80])> = None;
        let mut saw_offline = false;
        for t in tids {
            match razer_command(&d, kb != 0, t, 0x07, 0x80, 0x02) {
                razer::Reply::Ok(a) => {
                    found = Some((t, a));
                    break;
                }
                razer::Reply::Offline => saw_offline = true,
                _ => {}
            }
        }
        if found.is_none() && !saw_offline {
            continue;
        }
        done_pids.push(c.pid);
        let kind = match razer::pid_kind(c.pid) {
            PidKind::Keyboard => Kind::Keyboard,
            PidKind::Mouse => Kind::Mouse,
            PidKind::Unknown => Kind::Other,
        };
        let name = razer::clean_name(&d.product());
        let mut s = DeviceStatus::new(&format!("razer:{:04X}", c.pid), &name, kind, "Razer");
        s.grace = std::time::Duration::from_secs(120);
        match found {
            Some((tid, a)) => {
                s.percent = Some(razer::battery_percent(a[1]));
                if let razer::Reply::Ok(ch) = razer_command(&d, kb != 0, tid, 0x07, 0x84, 0x02) {
                    s.charging = ch[1] == 1;
                }
            }
            None => s.asleep = true,
        }
        out.push(s);
    }
    out
}

/// Tay cầm Xbox không dây qua XInput (4 mức pin).
fn poll_xinput() -> Vec<DeviceStatus> {
    use windows::Win32::UI::Input::XboxController::*;
    let mut out = Vec::new();
    for user in 0..4u32 {
        let mut info = XINPUT_BATTERY_INFORMATION::default();
        let r = unsafe { XInputGetBatteryInformation(user, BATTERY_DEVTYPE_GAMEPAD, &mut info) };
        if r != 0 || !xinput::is_battery_powered(info.BatteryType.0 as u8) {
            continue;
        }
        let Some(p) = xinput::level_percent(info.BatteryLevel.0 as u8) else { continue };
        let mut s = DeviceStatus::new(&format!("xinput:{user}"), &format!("Xbox controller {}", user + 1), Kind::Controller, "XInput");
        s.percent = Some(p);
        s.grace = std::time::Duration::from_secs(300);
        out.push(s);
    }
    out
}

fn wanted_hid(vid: u16, pid: u16) -> bool {
    (vid == sc580::VID_CABLE && pid == sc580::PID_CABLE)
        || (vid == sc580::VID_RECEIVER && pid == sc580::PID_RECEIVER)
        || vid == razer::VID
}

/// `gatt`: có đọc GATT dự phòng cho thiết bị BLE không có thuộc tính pin hay không (hiếm khi, vì dùng sóng BLE).
pub fn poll_all(gatt: bool) -> Vec<DeviceStatus> {
    let mut out = Vec::new();
    let colls = hid::enumerate(&wanted_hid);
    let sc580_found = poll_sc580(&colls);
    let have_sc580 = sc580_found.is_some();
    out.extend(sc580_found);
    out.extend(poll_razer(&colls));
    out.extend(poll_xinput());
    let mut ble_found = ble::poll_props();
    if gatt {
        let known: Vec<String> = ble_found.iter().map(|s| s.key.clone()).collect();
        ble_found.extend(ble::poll_gatt(&known));
    }
    for s in ble_found {
        // Cùng một chuột có thể thấy qua dongle và qua BLE: ưu tiên dongle/cáp (có trạng thái sạc).
        if have_sc580 && s.name.to_lowercase().contains("sc580") {
            continue;
        }
        out.push(s);
    }
    out
}
