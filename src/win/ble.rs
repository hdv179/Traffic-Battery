//! Pin của thiết bị Bluetooth LE đã ghép đôi, qua GATT Battery Service (0x180F / 0x2A19).

use crate::model::{DeviceStatus, Kind};
use std::time::Duration;
use windows::{
    core::Result,
    Devices::Bluetooth::GenericAttributeProfile::{GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids},
    Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice},
    Devices::Enumeration::DeviceInformation,
    Storage::Streams::DataReader,
};

fn read_level(dev: &BluetoothLEDevice) -> Result<Option<u8>> {
    let svcs = dev
        .GetGattServicesForUuidWithCacheModeAsync(GattServiceUuids::Battery()?, BluetoothCacheMode::Cached)?
        .get()?;
    if svcs.Status()? != GattCommunicationStatus::Success {
        return Ok(None);
    }
    for svc in svcs.Services()? {
        let chars = svc
            .GetCharacteristicsForUuidWithCacheModeAsync(GattCharacteristicUuids::BatteryLevel()?, BluetoothCacheMode::Uncached)?
            .get()?;
        if chars.Status()? != GattCommunicationStatus::Success {
            continue;
        }
        for ch in chars.Characteristics()? {
            let res = ch.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)?.get()?;
            if res.Status()? == GattCommunicationStatus::Success {
                let reader = DataReader::FromBuffer(&res.Value()?)?;
                return Ok(Some(reader.ReadByte()?.min(100)));
            }
        }
    }
    Ok(None)
}

fn kind_of(dev: &BluetoothLEDevice) -> Kind {
    // Appearance GAP: category 15 = HID; subcategory 1 bàn phím, 2 chuột, 3/4 tay cầm.
    if let Ok(a) = dev.Appearance() {
        let (cat, sub) = (a.Category().unwrap_or(0), a.SubCategory().unwrap_or(0));
        if cat == 15 {
            return match sub {
                1 => Kind::Keyboard,
                2 => Kind::Mouse,
                3 | 4 => Kind::Controller,
                _ => Kind::Other,
            };
        }
    }
    Kind::Other
}

fn poll_one(info: &DeviceInformation, skip: &[String]) -> Result<Option<DeviceStatus>> {
    let id = info.Id()?;
    let name = info.Name()?.to_string();
    let dev = BluetoothLEDevice::FromIdAsync(&id)?.get()?;
    let key = format!("ble:{:012X}", dev.BluetoothAddress()?);
    if skip.contains(&key) {
        let _ = dev.Close();
        return Ok(None);
    }
    let mut s = DeviceStatus::new(&key, &name, kind_of(&dev), "Bluetooth LE");
    s.grace = Duration::from_secs(1800);
    let res = if dev.ConnectionStatus()? != BluetoothConnectionStatus::Connected {
        s.asleep = true;
        Ok(Some(s))
    } else {
        match read_level(&dev) {
            Ok(Some(p)) => {
                s.percent = Some(p);
                Ok(Some(s))
            }
            Ok(None) => Ok(None), // thiết bị không có Battery Service
            Err(e) => Err(e),
        }
    };
    // Giải phóng kết nối: không giữ thiết bị mở giữa các lần đọc.
    let _ = dev.Close();
    res
}

/// Dự phòng: đọc GATT cho thiết bị mà Windows không có thuộc tính pin. Chỉ chạy thi thoảng
/// vì đọc GATT làm việc với sóng BLE (có thể gây giật chuột / bàn phím BLE).
pub fn poll_gatt(skip: &[String]) -> Vec<DeviceStatus> {
    let mut out = Vec::new();
    let mut run = || -> Result<()> {
        let sel = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
        let infos = DeviceInformation::FindAllAsyncAqsFilter(&sel)?.get()?;
        for info in infos {
            if let Ok(Some(s)) = poll_one(&info, skip) {
                out.push(s);
            }
        }
        Ok(())
    };
    let _ = run();
    out
}


// ---------- Thuộc tính pin do Windows điền sẵn (không phát sóng BLE) ----------

use windows::core::{w, GUID};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPROPKEY, DEVPROPTYPE};
use windows::Win32::Foundation::HWND;

/// DEVPKEY {104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2: mức pin 0..100 (kiểu BYTE) của thiết bị Bluetooth.
const KEY_BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5), pid: 2 };
/// DEVPKEY_NAME
const KEY_NAME: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC), pid: 10 };

/// Địa chỉ (12 hex) trong instance id dạng "BTHLE\\DEV_D203381007B9\\...".
pub fn address_from_instance(id: &str) -> Option<String> {
    let up = id.to_uppercase();
    if !up.starts_with("BTHLE\\DEV_") {
        return None;
    }
    let a: String = up["BTHLE\\DEV_".len()..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    (a.len() == 12).then_some(a)
}

fn prop_string(hdi: HDEVINFO, did: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<String> {
    let mut ty = DEVPROPTYPE::default();
    let mut buf = [0u8; 512];
    let mut need = 0u32;
    unsafe { SetupDiGetDevicePropertyW(hdi, did, key, &mut ty, Some(&mut buf), Some(&mut need), 0).ok()? };
    let u16s: Vec<u16> = buf[..(need as usize).min(buf.len()) / 2 * 2].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let n = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
    Some(String::from_utf16_lossy(&u16s[..n]))
}

/// Pin của mọi thiết bị Bluetooth LE ghép đôi mà Windows đã biết (đúng nguồn "Settings → Bluetooth").
pub fn poll_props() -> Vec<DeviceStatus> {
    let mut out = Vec::new();
    unsafe {
        let Ok(hdi) = SetupDiGetClassDevsW(None, w!("BTHLE"), HWND::default(), DIGCF_ALLCLASSES | DIGCF_PRESENT) else {
            return out;
        };
        let mut i = 0u32;
        loop {
            let mut did = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(hdi, i, &mut did).is_err() {
                break;
            }
            i += 1;
            let mut idbuf = [0u16; 260];
            if SetupDiGetDeviceInstanceIdW(hdi, &did, Some(&mut idbuf), None).is_err() {
                continue;
            }
            let n = idbuf.iter().position(|&c| c == 0).unwrap_or(idbuf.len());
            let id = String::from_utf16_lossy(&idbuf[..n]);
            let Some(addr) = address_from_instance(&id) else { continue };

            let mut ty = DEVPROPTYPE::default();
            let mut b = [0u8; 4];
            let mut need = 0u32;
            if SetupDiGetDevicePropertyW(hdi, &did, &KEY_BATTERY, &mut ty, Some(&mut b), Some(&mut need), 0).is_err() || need == 0 {
                continue;
            }
            let name = prop_string(hdi, &did, &KEY_NAME).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("BLE {addr}"));
            let mut s = DeviceStatus::new(&format!("ble:{addr}"), &name, Kind::Other, "Bluetooth LE");
            s.percent = Some(b[0].min(100));
            s.grace = Duration::from_secs(1800);
            out.push(s);
        }
        let _ = SetupDiDestroyDeviceInfoList(hdi);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::address_from_instance;
    #[test]
    fn parses_instance_id() {
        assert_eq!(address_from_instance("BTHLE\\Dev_d203381007b9\\9&1a2b&0&d203381007b9").as_deref(), Some("D203381007B9"));
        assert_eq!(address_from_instance("BTHLE\\MS_BTHLE\\x"), None);
        assert_eq!(address_from_instance("USB\\VID_1234"), None);
    }
}
