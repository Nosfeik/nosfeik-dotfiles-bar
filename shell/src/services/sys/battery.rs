//! System batteries only; USB-C supplies and peripheral batteries are excluded.
use serde_json::{json, Value};
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

fn field(path: &Path, name: &str) -> Option<String> {
    Some(fs::read_to_string(path.join(name)).ok()?.trim().to_owned())
}

fn number(path: &Path, name: &str) -> Option<f64> {
    let n: f64 = field(path, name)?.parse().ok()?;
    (n.is_finite() && n >= 0.0).then_some(n)
}

pub(super) fn read(root: &Path) -> Value {
    let Ok(entries) = fs::read_dir(root) else {
        return Value::Null;
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    let on_ac = paths
        .iter()
        .any(|p| field(p, "type").as_deref() == Some("Mains") && number(p, "online") == Some(1.0));
    for p in paths {
        if field(&p, "type").as_deref() != Some("Battery")
            || field(&p, "scope").as_deref() == Some("Device")
            || number(&p, "present") == Some(0.0)
        {
            continue;
        }
        let Some(percent) = number(&p, "capacity") else {
            continue;
        };
        let status = field(&p, "status").unwrap_or_else(|| "Unknown".into());
        let mut seconds = None;
        if status == "Charging" || status == "Discharging" {
            for (now, full, rate) in [
                ("energy_now", "energy_full", "power_now"),
                ("charge_now", "charge_full", "current_now"),
            ] {
                if let (Some(amount), Some(rate)) = (number(&p, now), number(&p, rate)) {
                    let remaining = if status == "Charging" {
                        number(&p, full).map(|full| (full - amount).max(0.0))
                    } else {
                        Some(amount)
                    };
                    if rate > 0.0 {
                        seconds = remaining.map(|n| (n / rate * 3600.0).round() as u64);
                        if seconds.is_some() {
                            break;
                        }
                    }
                }
            }
        }
        return json!({"name":p.file_name().unwrap_or_default().to_string_lossy(),
            "percent":percent.clamp(0.0, 100.0), "status":status, "on_ac":on_ac,
            "seconds_remaining":seconds});
    }
    Value::Null
}

/// Share the sys thread: poll the uevent socket until its next sample deadline.
/// Failure to open/bind falls back to the normal two-second sample.
pub(super) fn uevents() -> Option<OwnedFd> {
    let fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            libc::NETLINK_KOBJECT_UEVENT,
        )
    };
    if fd < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as u16;
    addr.nl_groups = 1;
    let result = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            &addr as *const _ as *const libc::sockaddr,
            std::mem::size_of_val(&addr) as libc::socklen_t,
        )
    };
    (result == 0).then_some(fd)
}

fn is_power_event(bytes: &[u8]) -> bool {
    bytes
        .split(|b| *b == 0)
        .any(|v| v == b"SUBSYSTEM=power_supply")
}

pub(super) fn wait(fd: Option<&OwnedFd>, deadline: Instant) {
    let Some(fd) = fd else {
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        return;
    };
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        let mut poll = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let result = unsafe { libc::poll(&mut poll, 1, left.as_millis().max(1) as i32) };
        if result < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            std::thread::sleep(left.min(Duration::from_secs(2)));
            return;
        }
        if result == 0 {
            continue;
        }
        if poll.revents & libc::POLLIN == 0 {
            std::thread::sleep(left);
            return;
        }
        let mut buf = [0u8; 8192];
        let mut changed = false;
        loop {
            let len = unsafe { libc::recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if len <= 0 {
                break;
            }
            changed |= is_power_event(&buf[..len as usize]);
        }
        if changed {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sysfs_batteries_and_estimates() {
        let root = std::env::temp_dir().join(format!("aylur-battery-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        assert_eq!(read(&root), Value::Null);
        let write = |dev: &str, fields: &[(&str, &str)]| {
            let p = root.join(dev);
            fs::create_dir_all(&p).unwrap();
            for (k, v) in fields {
                fs::write(p.join(k), v).unwrap();
            }
        };
        write(
            "BAT0",
            &[("type", "Battery"), ("scope", "Device"), ("capacity", "90")],
        );
        write("ucsi-source-psy", &[("type", "USB"), ("online", "1")]);
        assert_eq!(read(&root), Value::Null);
        write(
            "BAT1",
            &[
                ("type", "Battery"),
                ("capacity", "80"),
                ("status", "Not charging"),
            ],
        );
        write("ACAD", &[("type", "Mains"), ("online", "1")]);
        let b = read(&root);
        assert_eq!(b["name"], "BAT1");
        assert_eq!(b["on_ac"], true);
        assert_eq!(b["seconds_remaining"], Value::Null);
        write(
            "BAT1",
            &[
                ("status", "Discharging"),
                ("energy_now", "15000000"),
                ("power_now", "10000000"),
            ],
        );
        assert_eq!(read(&root)["seconds_remaining"], 5400);
        write(
            "BAT1",
            &[("status", "Charging"), ("energy_full", "50000000")],
        );
        assert_eq!(read(&root)["seconds_remaining"], 12600);
        write(
            "BAT1",
            &[
                ("power_now", "0"),
                ("charge_now", "2000"),
                ("charge_full", "4000"),
                ("current_now", "1000"),
            ],
        );
        assert_eq!(read(&root)["seconds_remaining"], 7200);
        write("BAT1", &[("current_now", "0")]);
        assert_eq!(read(&root)["seconds_remaining"], Value::Null);
        fs::remove_dir_all(root.join("BAT0")).unwrap();
        fs::rename(root.join("BAT1"), root.join("BAT0")).unwrap();
        assert_eq!(read(&root)["name"], "BAT0");
        write("BAT0", &[("present", "0")]);
        assert_eq!(read(&root), Value::Null);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn power_event_wakes_before_sampling_deadline() {
        let (reader, writer) = std::os::unix::net::UnixDatagram::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        let fd: OwnedFd = reader.into();
        writer.send(b"SUBSYSTEM=usb\0").unwrap();
        writer.send(b"SUBSYSTEM=power_supply\0").unwrap();
        let start = Instant::now();
        wait(Some(&fd), start + Duration::from_secs(2));
        assert!(start.elapsed() < Duration::from_secs(1));
        let start = Instant::now();
        wait(Some(&fd), start + Duration::from_millis(20));
        assert!(start.elapsed() >= Duration::from_millis(20));
    }

    #[test]
    fn filters_uevent_subsystem() {
        assert!(is_power_event(
            b"change@/devices/BAT1\0SUBSYSTEM=power_supply\0"
        ));
        assert!(!is_power_event(b"SUBSYSTEM=usb\0POWER_SUPPLY_NAME=BAT1\0"));
    }
}
