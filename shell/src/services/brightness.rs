//! Screen brightness for the osd: `aylur-shell brightness up|down|set N`.
//! brightnessctl does the write (it goes through logind, no root needed);
//! this picks the panel's backlight, since on hybrid laptops the first one
//! brightnessctl finds can be the dGPU's (nvidia_0), which controls nothing.

use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;

static OSD_SEQ: AtomicU64 = AtomicU64::new(0);

fn device() -> Option<String> {
    let names = std::fs::read_dir("/sys/class/backlight")
        .ok()?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    pick_device(names)
}

/// The panel backlight: amdgpu/intel first, then anything but nvidia.
/// Ties go to the alphabetically first name.
fn pick_device(mut names: Vec<String>) -> Option<String> {
    names.sort();
    let rank = |n: &str| match n {
        n if n.starts_with("amdgpu_bl") || n.starts_with("intel_backlight") => 0,
        n if n.starts_with("nvidia") => 2,
        _ => 1,
    };
    names.into_iter().min_by_key(|n| rank(n))
}

fn brightnessctl(dev: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new("brightnessctl")
        .args(["-d", dev, "-e4", "-n2"])
        .args(args)
        .output()
        .map_err(|e| format!("brightness: brightnessctl: {e}"))?;
    if !out.status.success() {
        return Err(format!("brightness: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Percent from `brightnessctl -m`: `name,class,raw,NN%,max`.
fn parse_percent(machine: &str) -> Option<i64> {
    machine.trim().split(',').nth(3)?.trim_end_matches('%').parse().ok()
}

/// brightnessctl's `set` value for `up`, `down` or `set N` (N rounded).
fn parse_value(args: &[&str]) -> Result<String, String> {
    match args {
        ["up"] => Ok("5%+".to_string()),
        ["down"] => Ok("5%-".to_string()),
        ["set", v] => Ok(format!(
            "{}%",
            v.parse::<f64>().map_err(|e| e.to_string())?.round() as i64
        )),
        _ => Err("brightness: expected up|down|set N".into()),
    }
}

pub fn command(args: &[&str]) -> Result<(), String> {
    let value = parse_value(args)?;
    let dev = device().ok_or("brightness: no backlight device")?;
    brightnessctl(&dev, &["-q", "set", &value])?;
    let level = parse_percent(&brightnessctl(&dev, &["-m"])?).unwrap_or(0);
    crate::bus::publish("brightness", &json!({ "level": level }));
    crate::bus::publish(
        "osd",
        &json!({"kind": "brightness", "seq": OSD_SEQ.fetch_add(1, Ordering::Relaxed) + 1}),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{command, parse_percent, parse_value, pick_device};

    fn pick(names: &[&str]) -> Option<String> {
        pick_device(names.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn parses_machine_output() {
        assert_eq!(parse_percent("amdgpu_bl1,backlight,30000,81%,65535\n"), Some(81));
        assert_eq!(parse_percent("garbage"), None);
    }

    #[test]
    fn ranks_panel_backlight_over_dgpu() {
        assert_eq!(pick(&[]), None);
        assert_eq!(
            pick(&["nvidia_0", "amdgpu_bl1"]).as_deref(),
            Some("amdgpu_bl1")
        );
        assert_eq!(
            pick(&["nvidia_0", "intel_backlight"]).as_deref(),
            Some("intel_backlight")
        );
        assert_eq!(
            pick(&["nvidia_0", "acpi_video0"]).as_deref(),
            Some("acpi_video0")
        );
        assert_eq!(pick(&["nvidia_0"]).as_deref(), Some("nvidia_0"));
        assert_eq!(
            pick(&["acpi_video0", "nvidia_0", "amdgpu_bl0"]).as_deref(),
            Some("amdgpu_bl0")
        );
        // amdgpu_bl and intel_backlight share the top rank: alphabetical wins.
        assert_eq!(
            pick(&["intel_backlight", "amdgpu_bl1"]).as_deref(),
            Some("amdgpu_bl1")
        );
        assert_eq!(
            pick(&["acpi_video1", "acpi_video0"]).as_deref(),
            Some("acpi_video0")
        );
    }

    #[test]
    fn parses_arguments() {
        assert_eq!(parse_value(&["up"]).unwrap(), "5%+");
        assert_eq!(parse_value(&["down"]).unwrap(), "5%-");
        assert_eq!(parse_value(&["set", "30"]).unwrap(), "30%");
        assert_eq!(parse_value(&["set", "42.6"]).unwrap(), "43%");
        assert_eq!(parse_value(&["set", "0"]).unwrap(), "0%");
        assert!(parse_value(&["set", "x"]).is_err());
        for bad in [&[][..], &["set"], &["up", "1"], &["sideways"]] {
            assert_eq!(
                parse_value(bad).unwrap_err(),
                "brightness: expected up|down|set N"
            );
        }
        // Bad arguments fail before any device lookup or brightnessctl call.
        assert!(command(&["set", "nope"]).is_err());
        assert!(command(&["sideways"]).is_err());
    }
}
