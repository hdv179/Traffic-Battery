//! Mô hình thiết bị + gộp kết quả poll (giữ giá trị cũ khi thiết bị ngủ / tạm mất).

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
    Other,
}

/// Kết quả một lần poll của một driver.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceStatus {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    pub via: String,
    /// None = chưa biết mức pin (vd đang sạc, chuột báo cố định 100).
    pub percent: Option<u8>,
    pub charging: bool,
    pub asleep: bool,
    /// Thời gian giữ lại sau lần thấy cuối cùng khi driver không còn trả thiết bị này.
    pub grace: Duration,
}

impl DeviceStatus {
    pub fn new(key: &str, name: &str, kind: Kind, via: &str) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            kind,
            via: via.into(),
            percent: None,
            charging: false,
            asleep: false,
            grace: Duration::from_secs(1800),
        }
    }
}

/// Thiết bị đã gộp, dùng để hiển thị.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    pub via: String,
    pub percent: Option<u8>,
    pub charging: bool,
    /// true: giá trị là giá trị cũ (thiết bị ngủ / không trả lời) -> hiển thị mờ.
    pub stale: bool,
}

struct Entry {
    status: DeviceStatus,
    last_percent: Option<u8>,
    last_seen: Instant,
    stale: bool,
}

#[derive(Default)]
pub struct Store {
    entries: Vec<Entry>,
}

impl Store {
    pub fn merge(&mut self, polled: Vec<DeviceStatus>, now: Instant) {
        for s in polled {
            if let Some(e) = self.entries.iter_mut().find(|e| e.status.key == s.key) {
                if s.percent.is_some() {
                    e.last_percent = s.percent;
                }
                e.stale = s.asleep;
                e.last_seen = now;
                e.status = s;
            } else {
                let last = s.percent;
                let stale = s.asleep;
                self.entries.push(Entry { status: s, last_percent: last, last_seen: now, stale });
            }
        }
        // Driver không trả thiết bị này lần này: giữ trong thời gian grace rồi bỏ.
        for e in self.entries.iter_mut() {
            if e.last_seen != now {
                e.stale = true;
            }
        }
        self.entries
            .retain(|e| now.saturating_duration_since(e.last_seen) <= e.status.grace);
    }

    pub fn shown(&self) -> Vec<Shown> {
        self.entries
            .iter()
            .map(|e| Shown {
                key: e.status.key.clone(),
                name: e.status.name.clone(),
                kind: e.status.kind,
                via: e.status.via.clone(),
                percent: e.status.percent.or(e.last_percent),
                charging: e.status.charging,
                stale: e.stale || e.status.percent.is_none() && !e.status.charging,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(key: &str, pct: Option<u8>) -> DeviceStatus {
        let mut s = DeviceStatus::new(key, "Mouse", Kind::Mouse, "test");
        s.percent = pct;
        s
    }

    #[test]
    fn keeps_last_level_while_charging_or_asleep() {
        let t0 = Instant::now();
        let mut store = Store::default();
        store.merge(vec![st("a", Some(80))], t0);
        let mut charging = st("a", None);
        charging.charging = true;
        store.merge(vec![charging], t0 + Duration::from_secs(60));
        let s = &store.shown()[0];
        assert_eq!(s.percent, Some(80));
        assert!(s.charging);
        assert!(!s.stale);

        let mut asleep = st("a", None);
        asleep.asleep = true;
        store.merge(vec![asleep], t0 + Duration::from_secs(120));
        assert!(store.shown()[0].stale);
        assert_eq!(store.shown()[0].percent, Some(80));
    }

    #[test]
    fn drops_after_grace() {
        let t0 = Instant::now();
        let mut store = Store::default();
        store.merge(vec![st("a", Some(50))], t0);
        store.merge(vec![], t0 + Duration::from_secs(600));
        assert_eq!(store.shown().len(), 1);
        assert!(store.shown()[0].stale);
        store.merge(vec![], t0 + Duration::from_secs(1900));
        assert!(store.shown().is_empty());
    }
}

/// Cảnh báo pin yếu: chỉ báo một lần khi vượt ngưỡng, báo lại sau khi pin hồi lên / cắm sạc.
#[derive(Default)]
pub struct AlertTracker {
    alerted: std::collections::HashSet<String>,
}

impl AlertTracker {
    /// Trả về (name, percent) của các thiết bị vừa xuống dưới ngưỡng.
    pub fn check(&mut self, devices: &[Shown], threshold: u8) -> Vec<(String, u8)> {
        let mut out = Vec::new();
        for d in devices {
            let Some(p) = d.percent else { continue };
            if !d.charging && !d.stale && p <= threshold {
                if self.alerted.insert(d.key.clone()) {
                    out.push((d.name.clone(), p));
                }
            } else if d.charging || p > threshold.saturating_add(5) {
                self.alerted.remove(&d.key);
            }
        }
        out
    }
}

#[cfg(test)]
mod alert_tests {
    use super::*;

    fn shown(p: u8, charging: bool, stale: bool) -> Shown {
        Shown { key: "k".into(), name: "Mouse".into(), kind: Kind::Mouse, via: "".into(), percent: Some(p), charging, stale }
    }

    #[test]
    fn alerts_once_and_rearms() {
        let mut t = AlertTracker::default();
        assert!(t.check(&[shown(30, false, false)], 15).is_empty());
        assert_eq!(t.check(&[shown(15, false, false)], 15), vec![("Mouse".to_string(), 15)]);
        assert!(t.check(&[shown(12, false, false)], 15).is_empty());
        // đang dao động quanh ngưỡng: chưa re-arm
        assert!(t.check(&[shown(18, false, false)], 15).is_empty());
        assert!(t.check(&[shown(14, false, false)], 15).is_empty());
        // sạc -> re-arm
        assert!(t.check(&[shown(20, true, false)], 15).is_empty());
        assert_eq!(t.check(&[shown(10, false, false)], 15).len(), 1);
    }

    #[test]
    fn stale_values_do_not_alert() {
        let mut t = AlertTracker::default();
        assert!(t.check(&[shown(5, false, true)], 15).is_empty());
    }
}
