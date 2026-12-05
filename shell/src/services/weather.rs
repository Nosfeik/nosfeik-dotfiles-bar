//! Current weather for one city from Open-Meteo (no API key).
//!
//! A background thread runs `curl` (already a dependency of the installer, so
//! no HTTP/TLS stack is linked into the binary) on startup, every 15 minutes
//! and on `weather refresh`. After a failure it retries with exponential
//! backoff (30 s → 15 min) and immediately when a default route reappears
//! (`/proc/net/route`, `/proc/net/ipv6_route`, checked every 10 s only while
//! failing). The last good value is cached in `bar-daemon/weather.json` and
//! published at startup; values older than six hours are withdrawn (`null`),
//! which hides the card.

use serde_json::{json, Value};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CITY: &str = "Ciudad de México";
const LATITUDE: f64 = 19.4326;
const LONGITUDE: f64 = -99.1332;

const INTERVAL: Duration = Duration::from_secs(15 * 60);
const BACKOFF_MIN: Duration = Duration::from_secs(30);
/// Longest single sleep while healthy: monotonic sleeps stop during
/// suspend, so the wall clock is checked at least this often.
const WALL_CHECK: Duration = Duration::from_secs(5 * 60);
const ROUTE_CHECK: Duration = Duration::from_secs(10);
const MAX_AGE_SECS: i64 = 6 * 3600;

/// Glyphs (Nerd Fonts Material Design, nf-md-weather_*).
pub const ICON_SUNNY: &str = "\u{F0599}";
pub const ICON_NIGHT: &str = "\u{F0594}";
pub const ICON_PARTLY_CLOUDY: &str = "\u{F0595}";
pub const ICON_NIGHT_PARTLY_CLOUDY: &str = "\u{F0F31}";
pub const ICON_CLOUDY: &str = "\u{F0590}";
pub const ICON_FOG: &str = "\u{F0591}";
pub const ICON_RAINY: &str = "\u{F0597}";
pub const ICON_POURING: &str = "\u{F0596}";
pub const ICON_SNOWY: &str = "\u{F0598}";
pub const ICON_SNOWY_RAINY: &str = "\u{F067F}";
pub const ICON_LIGHTNING: &str = "\u{F0593}";
pub const ICON_LIGHTNING_RAINY: &str = "\u{F067E}";
pub const ICON_HAIL: &str = "\u{F0592}";

/// The `current` block of an Open-Meteo forecast response.
#[derive(Debug, Clone, PartialEq)]
pub struct Current {
    pub temperature: f64,
    pub apparent: f64,
    pub code: u32,
    pub is_day: bool,
}

/// Parse `/v1/forecast?...&current=temperature_2m,apparent_temperature,weather_code,is_day`.
pub fn parse(body: &str) -> Option<Current> {
    let v: Value = serde_json::from_str(body).ok()?;
    let c = &v["current"];
    Some(Current {
        temperature: c["temperature_2m"].as_f64()?,
        apparent: c["apparent_temperature"].as_f64()?,
        code: u32::try_from(c["weather_code"].as_u64()?).ok()?,
        // Open-Meteo sends 1/0; missing means day.
        is_day: c["is_day"].as_i64() != Some(0),
    })
}

/// WMO weather interpretation code → Spanish description and glyph.
pub fn describe(code: u32, is_day: bool) -> (&'static str, &'static str) {
    let clear = if is_day { ICON_SUNNY } else { ICON_NIGHT };
    let partly = if is_day {
        ICON_PARTLY_CLOUDY
    } else {
        ICON_NIGHT_PARTLY_CLOUDY
    };
    match code {
        0 => ("Despejado", clear),
        1 => ("Mayormente despejado", partly),
        2 => ("Parcialmente nublado", partly),
        3 => ("Nublado", ICON_CLOUDY),
        45 => ("Niebla", ICON_FOG),
        48 => ("Niebla con escarcha", ICON_FOG),
        51 => ("Llovizna ligera", ICON_RAINY),
        53 => ("Llovizna", ICON_RAINY),
        55 => ("Llovizna intensa", ICON_RAINY),
        56 | 57 => ("Llovizna helada", ICON_SNOWY_RAINY),
        61 => ("Lluvia ligera", ICON_RAINY),
        63 => ("Lluvia", ICON_RAINY),
        65 => ("Lluvia intensa", ICON_POURING),
        66 | 67 => ("Lluvia helada", ICON_SNOWY_RAINY),
        71 => ("Nevada ligera", ICON_SNOWY),
        73 => ("Nevada", ICON_SNOWY),
        75 => ("Nevada intensa", ICON_SNOWY),
        77 => ("Granizo fino", ICON_HAIL),
        80 => ("Chubascos ligeros", ICON_RAINY),
        81 => ("Chubascos", ICON_POURING),
        82 => ("Chubascos fuertes", ICON_POURING),
        85 | 86 => ("Chubascos de nieve", ICON_SNOWY),
        95 => ("Tormenta", ICON_LIGHTNING_RAINY),
        96 | 99 => ("Tormenta con granizo", ICON_HAIL),
        _ => ("Desconocido", ICON_CLOUDY),
    }
}

/// The `weather` topic (see services/README.md). Temperatures are rounded °C.
pub fn topic(c: &Current, updated: i64) -> Value {
    let (description, icon) = describe(c.code, c.is_day);
    json!({
        "city": CITY,
        "temp": c.temperature.round() as i64,
        "feels_like": c.apparent.round() as i64,
        "code": c.code,
        "is_day": c.is_day,
        "description": description,
        "icon": icon,
        "updated": updated,
    })
}

fn url() -> String {
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={LATITUDE}&longitude={LONGITUDE}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day&timezone=auto"
    )
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn cache_path() -> std::path::PathBuf {
    super::util::cache_dir().join("weather.json")
}

fn fetch() -> Option<Current> {
    let out = Command::new("curl")
        .args(["-fsS", "--connect-timeout", "8", "--max-time", "20", &url()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse(std::str::from_utf8(&out.stdout).ok()?)
}

fn save(v: &Value) {
    let path = cache_path();
    let tmp = path.with_extension("json.tmp");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::write(&tmp, v.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Cached topic if it is recent enough to show.
fn load_cache() -> Option<Value> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(cache_path()).ok()?).ok()?;
    let age = now() - v["updated"].as_i64()?;
    (v["temp"].is_i64() && age < MAX_AGE_SECS).then_some(v)
}

/// A default IPv4 or IPv6 route that is up (not via loopback).
fn has_default_route() -> bool {
    let v4 = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let v4 = v4.lines().skip(1).any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() > 3
            && f[1] == "00000000"
            && u32::from_str_radix(f[3], 16).is_ok_and(|fl| fl & 1 != 0)
    });
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    let v6 = v6.lines().any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() == 10
            && f[0] == "00000000000000000000000000000000"
            && f[1] == "00"
            && f[9] != "lo"
            && u32::from_str_radix(f[8], 16).is_ok_and(|fl| fl & 1 != 0)
    });
    v4 || v6
}

fn backoff(failures: u32) -> Duration {
    (BACKOFF_MIN * 2u32.saturating_pow(failures.saturating_sub(1).min(10))).min(INTERVAL)
}

fn trigger() -> &'static Mutex<Option<Sender<()>>> {
    static T: OnceLock<Mutex<Option<Sender<()>>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(None))
}

pub fn start() {
    let (tx, rx) = mpsc::channel();
    *trigger().lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    std::thread::spawn(move || {
        let mut last_good = load_cache();
        if let Some(v) = &last_good {
            crate::bus::publish("weather", v);
        }
        let mut failures = 0u32;
        loop {
            // Repeated clicks while waiting collapse into this one fetch.
            while rx.try_recv().is_ok() {}
            match fetch() {
                Some(c) => {
                    let v = topic(&c, now());
                    crate::bus::publish("weather", &v);
                    save(&v);
                    last_good = Some(v);
                    failures = 0;
                }
                None => {
                    failures += 1;
                    let stale = last_good
                        .as_ref()
                        .and_then(|v| v["updated"].as_i64())
                        .is_none_or(|t| now() - t >= MAX_AGE_SECS);
                    if stale {
                        last_good = None;
                        crate::bus::publish("weather", &Value::Null);
                    }
                }
            }
            let ok = failures == 0;
            let wait = if ok { INTERVAL } else { backoff(failures) };
            let due = now() + wait.as_secs() as i64;
            let mut had_route = has_default_route();
            loop {
                let left = due - now();
                if left <= 0 {
                    break;
                }
                let cap = if ok { WALL_CHECK } else { ROUTE_CHECK };
                let step = Duration::from_secs(left as u64).min(cap);
                match rx.recv_timeout(step) {
                    Ok(()) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => std::thread::sleep(step),
                }
                if !ok {
                    let route = has_default_route();
                    if route && !had_route {
                        break;
                    }
                    had_route = route;
                }
            }
        }
    });
}

/// IPC: `weather refresh` fetches now (the card's button).
pub fn command(args: &[&str]) -> Result<(), String> {
    match args {
        ["refresh"] => {
            let guard = trigger().lock().unwrap_or_else(|e| e.into_inner());
            let tx = guard.as_ref().ok_or("weather: service not running")?;
            tx.send(())
                .map_err(|_| "weather: service stopped".to_string())
        }
        _ => Err(format!("weather: unknown command: {}", args.join(" "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"latitude":19.4375,"longitude":-99.125,"generationtime_ms":0.05,
        "utc_offset_seconds":-21600,"timezone":"America/Mexico_City","timezone_abbreviation":"GMT-6",
        "elevation":2240.0,"current_units":{"time":"iso8601","interval":"seconds",
        "temperature_2m":"°C","apparent_temperature":"°C","weather_code":"wmo code","is_day":""},
        "current":{"time":"2026-12-04T21:15","interval":900,"temperature_2m":16.6,
        "apparent_temperature":14.4,"weather_code":3,"is_day":0}}"#;

    #[test]
    fn parses_open_meteo_current() {
        let c = parse(SAMPLE).expect("sample parses");
        assert_eq!(
            c,
            Current {
                temperature: 16.6,
                apparent: 14.4,
                code: 3,
                is_day: false
            }
        );
        let v = topic(&c, 1_800_000_000);
        assert_eq!(v["temp"], 17);
        assert_eq!(v["feels_like"], 14);
        assert_eq!(v["description"], "Nublado");
        assert_eq!(v["icon"], ICON_CLOUDY);
        assert_eq!(v["city"], CITY);
        assert_eq!(v["updated"], 1_800_000_000);
    }

    #[test]
    fn rejects_errors_and_incomplete_bodies() {
        assert!(parse(r#"{"error":true,"reason":"Latitude must be in range"}"#).is_none());
        assert!(parse(r#"{"current":{"temperature_2m":10.0,"weather_code":0}}"#).is_none());
        assert!(parse("<html>502</html>").is_none());
        assert!(parse(
            r#"{"current":{"temperature_2m":-2.4,"apparent_temperature":-6,"weather_code":71}}"#
        )
        .is_some_and(|c| c.is_day && c.apparent == -6.0));
    }

    #[test]
    fn wmo_mapping() {
        assert_eq!(describe(0, true), ("Despejado", ICON_SUNNY));
        assert_eq!(describe(0, false), ("Despejado", ICON_NIGHT));
        assert_eq!(
            describe(2, false),
            ("Parcialmente nublado", ICON_NIGHT_PARTLY_CLOUDY)
        );
        assert_eq!(describe(3, true).0, "Nublado");
        assert_eq!(describe(48, true).1, ICON_FOG);
        assert_eq!(describe(65, true), ("Lluvia intensa", ICON_POURING));
        assert_eq!(describe(95, false), ("Tormenta", ICON_LIGHTNING_RAINY));
        assert_eq!(describe(99, true).0, "Tormenta con granizo");
        assert_eq!(describe(42, true), ("Desconocido", ICON_CLOUDY));
        // Every documented WMO code has its own description.
        for code in [
            0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 71, 73, 75, 77, 80, 81, 82,
            85, 86, 95, 96, 99,
        ] {
            assert_ne!(describe(code, true).0, "Desconocido", "code {code}");
        }
    }

    #[test]
    fn backoff_doubles_up_to_the_interval() {
        assert_eq!(backoff(1), Duration::from_secs(30));
        assert_eq!(backoff(2), Duration::from_secs(60));
        assert_eq!(backoff(5), Duration::from_secs(480));
        assert_eq!(backoff(6), INTERVAL);
        assert_eq!(backoff(100), INTERVAL);
    }
}
