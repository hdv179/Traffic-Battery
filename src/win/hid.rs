//! HID thô trên Windows: liệt kê collection, mở thiết bị, đọc/ghi overlapped có timeout.
//! Port từ src/hid.cpp của Wireless-Device-Battery-Monitor (GPL-3.0).

use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::IO::*;

#[derive(Clone, Debug)]
pub struct Coll {
    /// Đường dẫn thiết bị, kết thúc bằng NUL.
    pub path: Vec<u16>,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub in_len: u16,
    pub out_len: u16,
    pub feat_len: u16,
    pub iface: i32,
}

fn parse_hex_after(lower: &str, tag: &str) -> Option<u32> {
    let i = lower.find(tag)? + tag.len();
    let hex: String = lower[i..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    u32::from_str_radix(&hex, 16).ok()
}

/// Chỉ mở các thiết bị mà `filter(vid, pid)` chấp nhận (VID/PID đọc từ đường dẫn, không chạm vào thiết bị khác).
pub fn enumerate(filter: &dyn Fn(u16, u16) -> bool) -> Vec<Coll> {
    let mut out = Vec::new();
    unsafe {
        let guid = HidD_GetHidGuid();
        let Ok(di) = SetupDiGetClassDevsW(Some(&guid), PCWSTR::null(), HWND::default(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE)
        else {
            return out;
        };
        let mut idx = 0u32;
        loop {
            let mut ifd = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(di, None, &guid, idx, &mut ifd).is_err() {
                break;
            }
            idx += 1;

            let mut need = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(di, &ifd, None, 0, Some(&mut need), None);
            if need == 0 {
                continue;
            }
            let mut buf = vec![0u8; need as usize];
            let det = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*det).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(di, &ifd, Some(det), need, None, None).is_err() {
                continue;
            }
            let p = std::ptr::addr_of!((*det).DevicePath) as *const u16;
            let mut path = Vec::new();
            let mut i = 0;
            while *p.add(i) != 0 {
                path.push(*p.add(i));
                i += 1;
            }
            path.push(0);
            let path_str = String::from_utf16_lossy(&path[..path.len() - 1]);
            let lower = path_str.to_lowercase();
            let pvid = parse_hex_after(&lower, "vid_").unwrap_or(0) as u16;
            let ppid = parse_hex_after(&lower, "pid_").unwrap_or(0) as u16;
            if !filter(pvid, ppid) {
                continue;
            }

            let mut c = Coll { path: path.clone(), vid: 0, pid: 0, usage_page: 0, usage: 0, in_len: 0, out_len: 0, feat_len: 0, iface: -1 };
            let h = CreateFileW(
                PCWSTR(path.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            );
            match h {
                Ok(h) => {
                    let mut a = HIDD_ATTRIBUTES { Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
                    if HidD_GetAttributes(h, &mut a).as_bool() {
                        c.vid = a.VendorID;
                        c.pid = a.ProductID;
                    }
                    let mut pp = PHIDP_PREPARSED_DATA::default();
                    if HidD_GetPreparsedData(h, &mut pp).as_bool() {
                        let mut caps = HIDP_CAPS::default();
                        if HidP_GetCaps(pp, &mut caps) == HIDP_STATUS_SUCCESS {
                            c.usage_page = caps.UsagePage;
                            c.usage = caps.Usage;
                            c.in_len = caps.InputReportByteLength;
                            c.out_len = caps.OutputReportByteLength;
                            c.feat_len = caps.FeatureReportByteLength;
                        }
                        let _ = HidD_FreePreparsedData(pp);
                    }
                    let _ = CloseHandle(h);
                }
                Err(_) => {
                    // Thiết bị bị khoá độc quyền: lấy VID/PID từ đường dẫn.
                    c.vid = parse_hex_after(&lower, "vid_").unwrap_or(0) as u16;
                    c.pid = parse_hex_after(&lower, "pid_").unwrap_or(0) as u16;
                    if c.vid == 0 || c.pid == 0 {
                        continue;
                    }
                }
            }
            if let Some(v) = parse_hex_after(&lower, "&mi_") {
                c.iface = v as i32;
            }
            out.push(c);
        }
        let _ = SetupDiDestroyDeviceInfoList(di);
    }
    out
}

/// Thiết bị HID đang mở (overlapped).
pub struct Dev {
    h: HANDLE,
    in_len: usize,
    out_len: usize,
}

impl Drop for Dev {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.h);
        }
    }
}

impl Dev {
    pub fn open(c: &Coll) -> Option<Dev> {
        let h = unsafe {
            CreateFileW(
                PCWSTR(c.path.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .ok()?;
        Some(Dev { h, in_len: c.in_len as usize, out_len: c.out_len as usize })
    }

    /// Ghi một output report (byte đầu = report id, 0 nếu không đánh số).
    pub fn write(&self, data: &[u8], timeout_ms: u32) -> bool {
        if self.out_len == 0 || data.is_empty() {
            return false;
        }
        let mut buf = vec![0u8; self.out_len];
        let n = buf.len().min(data.len());
        buf[..n].copy_from_slice(&data[..n]);
        unsafe {
            let Ok(ev) = CreateEventW(None, true, false, None) else { return false };
            let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
            let mut done = false;
            let mut got = 0u32;
            let started = WriteFile(self.h, Some(&buf), None, Some(&mut ov));
            if started.is_ok() || windows::Win32::Foundation::GetLastError() == ERROR_IO_PENDING {
                if WaitForSingleObject(ev, timeout_ms) == WAIT_OBJECT_0 {
                    done = GetOverlappedResult(self.h, &ov, &mut got, false).is_ok();
                } else {
                    let _ = CancelIo(self.h);
                    done = GetOverlappedResult(self.h, &ov, &mut got, true).is_ok();
                }
            }
            let _ = CloseHandle(ev);
            done
        }
    }

    /// Đọc một input report; bỏ byte report id 0 đầu frame (giống hidapi). None = timeout / lỗi.
    pub fn read(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        if self.in_len == 0 {
            return None;
        }
        let mut tmp = vec![0u8; self.in_len];
        unsafe {
            let ev = CreateEventW(None, true, false, None).ok()?;
            let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
            let mut got = 0u32;
            let mut done = false;
            let started = ReadFile(self.h, Some(&mut tmp), None, Some(&mut ov));
            if started.is_ok() || windows::Win32::Foundation::GetLastError() == ERROR_IO_PENDING {
                if timeout_ms > 0 && WaitForSingleObject(ev, timeout_ms) == WAIT_OBJECT_0 {
                    done = GetOverlappedResult(self.h, &ov, &mut got, false).is_ok();
                } else {
                    let _ = CancelIo(self.h);
                    done = GetOverlappedResult(self.h, &ov, &mut got, true).is_ok();
                }
            }
            let _ = CloseHandle(ev);
            if !done || got == 0 {
                return None;
            }
            let off = if tmp[0] == 0 { 1 } else { 0 };
            Some(tmp[off..got as usize].to_vec())
        }
    }

    /// Bỏ các report cũ còn trong hàng đợi.
    pub fn flush(&self) {
        for _ in 0..64 {
            if self.read(0).is_none() {
                break;
            }
        }
    }
}

/// Thiết bị mở không overlapped, dùng cho feature report (HidD_SetFeature / HidD_GetFeature).
pub struct FeatureDev {
    h: HANDLE,
}

impl Drop for FeatureDev {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.h);
        }
    }
}

impl FeatureDev {
    pub fn open(c: &Coll) -> Option<FeatureDev> {
        let h = unsafe {
            CreateFileW(
                PCWSTR(c.path.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .ok()?;
        Some(FeatureDev { h })
    }

    /// `data[0]` = report id.
    pub fn set_feature(&self, data: &[u8]) -> bool {
        unsafe { HidD_SetFeature(self.h, data.as_ptr() as *const _, data.len() as u32).as_bool() }
    }

    /// Đọc feature report `report_id`, trả về `len` byte (byte 0 = report id).
    pub fn get_feature(&self, report_id: u8, len: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        unsafe { HidD_GetFeature(self.h, buf.as_mut_ptr() as *mut _, len as u32).as_bool() }.then_some(buf)
    }

    pub fn product(&self) -> String {
        let mut buf = [0u16; 128];
        let ok = unsafe { HidD_GetProductString(self.h, buf.as_mut_ptr() as *mut _, (buf.len() * 2) as u32).as_bool() };
        if !ok {
            return String::new();
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..n])
    }
}
