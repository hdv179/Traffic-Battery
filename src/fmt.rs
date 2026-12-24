//! Định dạng số liệu hiển thị.

pub fn speed(bps: f64) -> String {
    let b = bps.max(0.0);
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} GB/s", b / 1024.0 / 1024.0 / 1024.0)
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.2} MB/s", b / 1024.0 / 1024.0)
    } else if b >= 1024.0 {
        format!("{:.1} KB/s", b / 1024.0)
    } else {
        format!("{:.0} B/s", b)
    }
}

/// Định dạng tốc độ theo tuỳ chọn: đơn vị cố định, gọn, ẩn đơn vị, dấu cách.
pub fn speed_opts(bps: f64, unit: crate::config::SpeedUnit, short: bool, hide_unit: bool, sep_space: bool) -> String {
    use crate::config::SpeedUnit::*;
    let b = bps.max(0.0);
    let (val, u) = match unit {
        Kb => (b / 1024.0, "KB/s"),
        Mb => (b / 1024.0 / 1024.0, "MB/s"),
        Auto => {
            if b >= 1024.0 * 1024.0 * 1024.0 {
                (b / 1024.0 / 1024.0 / 1024.0, "GB/s")
            } else if b >= 1024.0 * 1024.0 {
                (b / 1024.0 / 1024.0, "MB/s")
            } else if b >= 1024.0 {
                (b / 1024.0, "KB/s")
            } else {
                (b, "B/s")
            }
        }
    };
    let num = if short {
        if val >= 100.0 || u == "B/s" { format!("{:.0}", val) } else { format!("{:.1}", val) }
    } else if u == "B/s" {
        format!("{:.0}", val)
    } else {
        format!("{:.2}", val)
    };
    if hide_unit {
        return num;
    }
    let u = if short { u.replace("B/s", "/s").replace("/s", "") + "" } else { u.to_string() };
    let u = if short { format!("{}", u) } else { u };
    format!("{}{}{}", num, if sep_space { " " } else { "" }, u)
}

pub fn bytes(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", n)
    } else {
        format!("{:.2} {}", v, U[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speeds() {
        assert_eq!(speed(0.0), "0 B/s");
        assert_eq!(speed(1536.0), "1.5 KB/s");
        assert_eq!(speed(3.0 * 1024.0 * 1024.0), "3.00 MB/s");
    }
    #[test]
    fn speed_options() {
        use crate::config::SpeedUnit::*;
        assert_eq!(speed_opts(2048.0, Auto, false, false, true), "2.00 KB/s");
        assert_eq!(speed_opts(2048.0, Auto, false, false, false), "2.00KB/s");
        assert_eq!(speed_opts(2048.0, Mb, false, false, true), "0.00 MB/s");
        assert_eq!(speed_opts(3.0 * 1048576.0, Kb, false, false, true), "3072.00 KB/s");
        assert_eq!(speed_opts(2048.0, Auto, false, true, true), "2.00");
        assert_eq!(speed_opts(2048.0, Auto, true, false, true), "2.0 K");
    }

    #[test]
    fn sizes() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(1024 * 1024 * 5), "5.00 MB");
    }
}
