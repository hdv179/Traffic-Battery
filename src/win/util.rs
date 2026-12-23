use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn tick() -> u64 {
    unsafe { GetTickCount64() }
}

/// Ngày hiện tại theo giờ máy, dạng "YYYY-MM-DD".
pub fn local_date() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// Đọc DWORD trong HKCU.
pub fn hkcu_dword(subkey: &str, value: &str) -> Option<u32> {
    let sk = wide(subkey);
    let v = wide(value);
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    if r == ERROR_SUCCESS {
        Some(data)
    } else {
        None
    }
}

/// Windows đang ở chế độ sáng? `apps`: true = ứng dụng, false = taskbar/hệ thống.
pub fn system_is_light(apps: bool) -> bool {
    let name = if apps { "AppsUseLightTheme" } else { "SystemUsesLightTheme" };
    hkcu_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", name).map_or(false, |v| v != 0)
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "TrafficBattery";

pub fn autostart_enabled() -> bool {
    let sk = wide(RUN_KEY);
    let v = wide(RUN_VALUE);
    let mut size = 0u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, None, Some(&mut size))
    };
    r == ERROR_SUCCESS
}

pub fn set_autostart(on: bool) {
    let sk = wide(RUN_KEY);
    let v = wide(RUN_VALUE);
    unsafe {
        if on {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = wide(&format!("\"{}\"", exe.display()));
                let bytes = std::slice::from_raw_parts(cmd.as_ptr() as *const u8, cmd.len() * 2);
                let _ = RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(sk.as_ptr()),
                    PCWSTR(v.as_ptr()),
                    REG_SZ.0,
                    Some(bytes.as_ptr() as *const _),
                    bytes.len() as u32,
                );
            }
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), PCWSTR(v.as_ptr()));
        }
    }
}
