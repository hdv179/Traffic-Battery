//! Số liệu phần cứng: GPU usage (PDH "GPU Engine"), nhiệt độ GPU NVIDIA (NVML nạp động),
//! phát hiện ứng dụng toàn màn hình.

use std::collections::HashMap;
use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Performance::*;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};

struct Gpu {
    query: isize,
    counter: isize,
}

struct Nvml {
    get_temp: unsafe extern "C" fn(*mut core::ffi::c_void, u32, *mut u32) -> i32,
    device: *mut core::ffi::c_void,
}

pub struct Hw {
    gpu: Option<Gpu>,
    nvml: Option<Nvml>,
}

impl Hw {
    pub fn new() -> Hw {
        Hw { gpu: open_gpu(), nvml: open_nvml() }
    }

    /// % dùng GPU: lấy engine bận nhất (giống Task Manager). Lần gọi đầu trả None.
    pub fn gpu_usage(&mut self) -> Option<f32> {
        let g = self.gpu.as_ref()?;
        unsafe {
            if PdhCollectQueryData(g.query) != 0 {
                return None;
            }
            let (mut size, mut count) = (0u32, 0u32);
            // Lần đầu hỏi kích thước (PDH_MORE_DATA).
            PdhGetFormattedCounterArrayW(g.counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            if size == 0 || count == 0 {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(g.counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
                return None;
            }
            let mut per_type: HashMap<String, f64> = HashMap::new();
            for i in 0..count as usize {
                let it = &*items.add(i);
                let name = it.szName.to_string().unwrap_or_default();
                let val = it.FmtValue.Anonymous.doubleValue;
                if let Some(pos) = name.find("engtype_") {
                    *per_type.entry(name[pos + 8..].to_string()).or_default() += val;
                }
            }
            per_type.values().cloned().fold(None, |a: Option<f64>, v| Some(a.map_or(v, |x| x.max(v)))).map(|v| v.clamp(0.0, 100.0) as f32)
        }
    }

    /// Nhiệt độ GPU NVIDIA (°C).
    pub fn gpu_temp(&mut self) -> Option<f32> {
        let n = self.nvml.as_ref()?;
        let mut t = 0u32;
        let r = unsafe { (n.get_temp)(n.device, 0, &mut t) };
        (r == 0).then_some(t as f32)
    }
}

impl Drop for Hw {
    fn drop(&mut self) {
        if let Some(g) = &self.gpu {
            unsafe {
                PdhCloseQuery(g.query);
            }
        }
    }
}

fn open_gpu() -> Option<Gpu> {
    unsafe {
        let mut q = 0isize;
        if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
            return None;
        }
        let mut c = 0isize;
        if PdhAddEnglishCounterW(q, w!(r"\GPU Engine(*)\Utilization Percentage"), 0, &mut c) != 0 {
            PdhCloseQuery(q);
            return None;
        }
        let _ = PdhCollectQueryData(q);
        Some(Gpu { query: q, counter: c })
    }
}

fn open_nvml() -> Option<Nvml> {
    unsafe {
        let lib = LoadLibraryW(w!("nvml.dll"))
            .or_else(|_| LoadLibraryW(w!(r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll")))
            .ok()?;
        let init = GetProcAddress(lib, PCSTR(b"nvmlInit_v2\0".as_ptr()))?;
        let by_index = GetProcAddress(lib, PCSTR(b"nvmlDeviceGetHandleByIndex_v2\0".as_ptr()))?;
        let get_temp = GetProcAddress(lib, PCSTR(b"nvmlDeviceGetTemperature\0".as_ptr()))?;
        let init: unsafe extern "C" fn() -> i32 = std::mem::transmute(init);
        let by_index: unsafe extern "C" fn(u32, *mut *mut core::ffi::c_void) -> i32 = std::mem::transmute(by_index);
        let get_temp: unsafe extern "C" fn(*mut core::ffi::c_void, u32, *mut u32) -> i32 = std::mem::transmute(get_temp);
        if init() != 0 {
            return None;
        }
        let mut dev = std::ptr::null_mut();
        if by_index(0, &mut dev) != 0 || dev.is_null() {
            return None;
        }
        Some(Nvml { get_temp, device: dev })
    }
}

/// Có game / video / bản trình chiếu toàn màn hình đang chạy?
pub struct DriveInfo {
    pub name: String,
    pub used: u64,
    pub total: u64,
}

/// Returns fixed local drives (e.g. `C:\`) with used & total bytes.
pub fn storage_info() -> Vec<DriveInfo> {
    let mut out = Vec::new();
    unsafe {
        let mut buf = [0u16; 256];
        let len = GetLogicalDriveStringsW(Some(&mut buf)) as usize;
        if len == 0 || len > buf.len() {
            return out;
        }
        let mut start = 0;
        while start < len {
            let end = buf[start..len].iter().position(|&c| c == 0).map_or(len, |p| start + p);
            if end > start {
                let slice = &buf[start..=end];
                if GetDriveTypeW(PCWSTR(slice.as_ptr())) == 3 {
                    let (mut total, mut free) = (0u64, 0u64);
                    if GetDiskFreeSpaceExW(PCWSTR(slice.as_ptr()), None, Some(&mut total), Some(&mut free)).is_ok() && total > 0 {
                        let name = String::from_utf16_lossy(&buf[start..end]).trim_end_matches('\\').to_string();
                        out.push(DriveInfo { name, used: total.saturating_sub(free), total });
                    }
                }
            }
            start = end + 1;
        }
    }
    out
}

pub fn fullscreen_active() -> bool {
    unsafe {
        match SHQueryUserNotificationState() {
            Ok(s) => s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE,
            Err(_) => false,
        }
    }
}
