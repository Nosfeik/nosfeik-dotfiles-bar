//! CPU / RAM / disk / uptime / network from /proc and /sys, plus the clock,
//! published together as the `sys` topic. No processes are spawned; one
//! sample every two seconds.

mod battery;

use super::util::human_bytes;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(2);

pub fn start() {
    thread::spawn(sys_loop);
}

// ---------------------------------------------------------------- clock

fn clock() -> serde_json::Value {
    let now = chrono::Local::now();
    json!({
        "hour": now.format("%H").to_string(),
        "minutes": now.format("%M").to_string(),
        "date": now.format("%b. %d. %A").to_string(),
        "panel": now.format("%H:%M  |  %b. %d. %A").to_string(),
    })
}

// ---------------------------------------------------------------- system

#[derive(Default, Clone, Copy)]
struct CpuSample {
    idle: u64,
    total: u64,
}

fn read_cpu() -> Option<CpuSample> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().next()?;
    let mut vals = [0u64; 8];
    let mut count = 0;
    for (dst, word) in vals.iter_mut().zip(line.split_whitespace().skip(1)) {
        *dst = word.parse().ok()?;
        count += 1;
    }
    if count < 4 {
        return None;
    }
    // user nice system idle iowait irq softirq steal (guest is already in user)
    let idle = vals[3] + vals[4];
    let total = vals.iter().take(8).sum();
    Some(CpuSample { idle, total })
}

fn read_mem() -> (f64, u64, u64) {
    let info = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let field = |name: &str| -> u64 {
        info.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    let total = field("MemTotal:") * 1024;
    let avail = field("MemAvailable:") * 1024;
    let used = total.saturating_sub(avail);
    let pct = if total > 0 {
        used as f64 * 100.0 / total as f64
    } else {
        0.0
    };
    (pct, used, total)
}

fn read_disk(path: &str) -> (f64, u64, u64) {
    let cpath = std::ffi::CString::new(path).unwrap_or_default();
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(cpath.as_ptr(), &mut st) } != 0 {
        return (0.0, 0, 0);
    }
    let frsize = st.f_frsize as u64;
    let total = st.f_blocks as u64 * frsize;
    let used = total.saturating_sub(st.f_bfree as u64 * frsize);
    // same formula as df: used / (used + available to unprivileged users)
    let denom = used + st.f_bavail as u64 * frsize;
    let pct = if denom > 0 {
        used as f64 * 100.0 / denom as f64
    } else {
        0.0
    };
    (pct, used, total)
}

fn read_uptime() -> String {
    let secs = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
        })
        .unwrap_or(0.0) as u64;
    let (days, hours, mins) = (secs / 86400, secs % 86400 / 3600, secs % 3600 / 60);
    match (days, hours) {
        (0, 0) => format!("{mins} min"),
        (0, h) => format!("{h}:{mins:02}"),
        (d, h) => format!("{d}d {h}:{mins:02}"),
    }
}

/// Interface of the default route, from /proc/net/route.
fn default_iface() -> Option<String> {
    let routes = fs::read_to_string("/proc/net/route").ok()?;
    routes.lines().skip(1).find_map(|l| {
        let cols: Vec<&str> = l.split_whitespace().collect();
        let flags = u32::from_str_radix(cols.get(3)?, 16).ok()?;
        (cols.get(1) == Some(&"00000000") && flags & 1 == 1).then(|| cols[0].to_string())
    })
}

fn read_counter(iface: &str, name: &str) -> u64 {
    fs::read_to_string(format!("/sys/class/net/{iface}/statistics/{name}"))
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

/// Wi-Fi link quality in percent.
#[derive(Default)]
struct WifiCache {
    iface: String,
    at: Option<Instant>,
    quality: Option<f64>,
    ssid: String,
    ssid_iface: String,
    ssid_at: Option<Instant>,
}
impl WifiCache {
    fn ssid(&mut self, iface: &str) -> &str {
        if self.ssid_iface != iface || self.ssid_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(10)) {
            self.ssid = std::process::Command::new("iw")
                .args(["dev", iface, "link"]).output().ok()
                .map(|o| parse_iw_ssid(&String::from_utf8_lossy(&o.stdout)).to_owned())
                .unwrap_or_default();
            self.ssid_iface = iface.to_owned();
            self.ssid_at = Some(Instant::now());
        }
        &self.ssid
    }

    fn quality(&mut self, iface: &str) -> Option<f64> {
        if let Some(q) = proc_wireless_quality(iface) {
            return Some(q);
        }
        if self.iface != iface
            || self
                .at
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
        {
            self.iface.clear();
            self.iface.push_str(iface);
            self.quality = iw_quality(iface);
            self.at = Some(Instant::now());
        }
        self.quality
    }
}

/// Newer drivers (mt7925, ath12k...) leave /proc/net/wireless empty; ask
/// nl80211 through `iw` instead. dBm mapped like NetworkManager:
/// -100 dBm = 0 %, -50 dBm = 100 %.
fn iw_quality(iface: &str) -> Option<f64> {
    let out = std::process::Command::new("iw")
        .args(["dev", iface, "link"])
        .output()
        .ok()?;
    parse_iw_signal(&String::from_utf8_lossy(&out.stdout))
}

fn parse_iw_ssid(text: &str) -> &str {
    text.lines().find_map(|line| line.trim().strip_prefix("SSID: ")).unwrap_or("")
}

fn parse_iw_signal(text: &str) -> Option<f64> {
    let dbm: f64 = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("signal:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some((2.0 * (dbm + 100.0)).clamp(0.0, 100.0))
}

fn proc_wireless_quality(iface: &str) -> Option<f64> {
    let data = fs::read_to_string("/proc/net/wireless").ok()?;
    let line = data
        .lines()
        .find(|l| l.trim_start().starts_with(&format!("{iface}:")))?;
    let q: f64 = line
        .split_whitespace()
        .nth(2)?
        .trim_end_matches('.')
        .parse()
        .ok()?;
    Some((q / 70.0 * 100.0).clamp(0.0, 100.0))
}

struct NetState {
    iface: String,
    rx: u64,
    tx: u64,
    at: Instant,
}

fn network(prev: &mut Option<NetState>, wifi: &mut WifiCache) -> serde_json::Value {
    let Some(iface) = default_iface() else {
        *prev = None;
        wifi.iface.clear();
        wifi.at = None;
        wifi.ssid_at = None;
        return json!({"type": "none", "iface": "", "icon": "󰤮", "style": "none",
                      "label": "Disconnected", "rx": "0B", "tx": "0B"});
    };
    let (rx, tx, now) = (
        read_counter(&iface, "rx_bytes"),
        read_counter(&iface, "tx_bytes"),
        Instant::now(),
    );
    let (rx_rate, tx_rate) = match prev {
        Some(p) if p.iface == iface => {
            let dt = now.duration_since(p.at).as_secs_f64().max(0.1);
            (
                rx.saturating_sub(p.rx) as f64 / dt,
                tx.saturating_sub(p.tx) as f64 / dt,
            )
        }
        _ => (0.0, 0.0),
    };
    *prev = Some(NetState {
        iface: iface.clone(),
        rx,
        tx,
        at: now,
    });

    let wireless = Path::new(&format!("/sys/class/net/{iface}/wireless")).exists();
    let ssid = if wireless { wifi.ssid(&iface).to_owned() } else { String::new() };
    let (kind, icon, style) = if wireless {
        let q = wifi.quality(&iface).unwrap_or(0.0);
        let icons = ["󰤮", "󰤯", "󰤟", "󰤢", "󰤥", "󰤨"];
        let idx = ((q / 20.0).ceil() as usize).min(5);
        let style = match idx {
            0..=2 => "low",
            3 | 4 => "medium",
            _ => "high",
        };
        ("wifi", icons[idx], style)
    } else {
        ("wired", "󰛳", "")
    };
    let (rx_s, tx_s) = (human_bytes(rx_rate), human_bytes(tx_rate));
    json!({
        "type": kind,
        "ssid": ssid,
        "iface": iface,
        "icon": icon,
        "style": style,
        "label": format!("{iface}  {rx_s}/s  {tx_s}/s"),
        "rx": format!("{rx_s}/s"),
        "tx": format!("{tx_s}/s"),
    })
}

fn sys_loop() {
    let mut prev_cpu = read_cpu().unwrap_or_default();
    let mut prev_net = None;
    let mut wifi = WifiCache::default();
    let events = battery::uevents();
    let mut next_sample = Instant::now();
    loop {
        battery::wait(events.as_ref(), next_sample);
        if Instant::now() >= next_sample {
            next_sample = Instant::now() + INTERVAL;
        }
        let cpu = read_cpu().unwrap_or(prev_cpu);
        let (dt, di) = (
            cpu.total.saturating_sub(prev_cpu.total),
            cpu.idle.saturating_sub(prev_cpu.idle),
        );
        let cpu_pct = if dt > 0 {
            (dt - di.min(dt)) as f64 * 100.0 / dt as f64
        } else {
            0.0
        };
        prev_cpu = cpu;
        let (ram_pct, ram_used, ram_total) = read_mem();
        let (disk_pct, disk_used, disk_total) = read_disk("/");
        crate::bus::publish(
            "sys",
            &json!({
                "cpu": cpu_pct.round(),
                "ram": ram_pct.round(),
                "ram_used": human_bytes(ram_used as f64),
                "ram_total": human_bytes(ram_total as f64),
                "disk": disk_pct.round(),
                "disk_used": human_bytes(disk_used as f64),
                "disk_total": human_bytes(disk_total as f64),
                "uptime": read_uptime(),
                "clock": clock(),
                "network": network(&mut prev_net, &mut wifi),
                "battery": battery::read(Path::new("/sys/class/power_supply")),
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_iw_signal, parse_iw_ssid};

    #[test]
    fn parses_ssid_with_spaces() {
        assert_eq!(parse_iw_ssid("Connected to aa:bb\n\tSSID: Casa principal\n"), "Casa principal");
        assert_eq!(parse_iw_ssid("Not connected.\n"), "");
    }

    #[test]
    fn iw_signal_maps_to_percent() {
        let out = "Connected to aa:bb (on wlp99s0)\n\tSSID: Home\n\tsignal: -58 dBm\n";
        assert_eq!(parse_iw_signal(out), Some(84.0));
        assert_eq!(parse_iw_signal("\tsignal: -30 dBm\n"), Some(100.0));
        assert_eq!(parse_iw_signal("Not connected.\n"), None);
    }
}
