//! Private bus pretending to be the system bus: never writes to real hardware.
use aylur_shell::{bus, services::rog};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use zbus::blocking::{connection::Builder, Connection, Proxy};

struct Platform {
    profile: u32,
    limit: u8,
    ppt: bool,
}
#[zbus::interface(name = "xyz.ljones.Platform")]
impl Platform {
    #[zbus(property)]
    fn platform_profile(&self) -> u32 {
        self.profile
    }
    #[zbus(property)]
    fn set_platform_profile(&mut self, v: u32) {
        self.profile = v;
    }
    #[zbus(property)]
    fn platform_profile_choices(&self) -> Vec<u32> {
        vec![3, 2, 0, 1]
    }
    #[zbus(property)]
    fn charge_control_end_threshold(&self) -> u8 {
        self.limit
    }
    #[zbus(property)]
    fn set_charge_control_end_threshold(&mut self, v: u8) {
        self.limit = v;
    }
    #[zbus(property)]
    fn enable_ppt_group(&self) -> bool {
        self.ppt
    }
    #[zbus(property)]
    fn set_enable_ppt_group(&mut self, enabled: bool) {
        self.ppt = enabled;
    }
}
struct Aura {
    brightness: u32,
}
#[zbus::interface(name = "xyz.ljones.Aura")]
impl Aura {
    #[zbus(property)]
    fn brightness(&self) -> u32 {
        self.brightness
    }
    #[zbus(property)]
    fn set_brightness(&mut self, v: u32) {
        self.brightness = v;
    }
    #[zbus(property)]
    fn supported_brightness(&self) -> Vec<u32> {
        vec![0, 1, 2, 3]
    }
    #[zbus(property)]
    fn supported_basic_modes(&self) -> Vec<u32> {
        vec![0]
    }
    #[zbus(property)]
    #[allow(clippy::type_complexity)] // D-Bus tuple signature matches the device interface.
    fn led_mode_data(&self) -> (u32, u32, (u8, u8, u8), (u8, u8, u8), String, String) {
        (0, 0, (166, 0, 0), (0, 0, 0), "Med".into(), "Right".into())
    }
}
type Eight = (u8, u8, u8, u8, u8, u8, u8, u8);
type RawCurve = (String, Eight, Eight, bool);
fn default_curve() -> RawCurve {
    (
        "CPU".into(),
        (0, 30, 60, 90, 120, 150, 200, 255),
        (20, 30, 40, 50, 60, 70, 80, 90),
        false,
    )
}
struct Fans {
    curve: RawCurve,
    writes: Arc<AtomicUsize>,
}
#[zbus::interface(name = "xyz.ljones.FanCurves")]
impl Fans {
    fn fan_curve_data(&self, _profile: u32) -> Vec<RawCurve> {
        vec![self.curve.clone()]
    }
    fn set_fan_curves_enabled(&mut self, _profile: u32, enabled: bool) {
        self.curve.3 = enabled;
    }
    fn set_fan_curve(&mut self, profile: u32, curve: RawCurve) {
        assert_eq!(profile, 2);
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.curve = curve;
    }
    fn set_curves_to_defaults(&mut self, profile: u32) {
        assert_eq!(profile, 2);
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.curve = default_curve();
    }
}
struct Armoury {
    writes: Arc<AtomicUsize>,
    fail: bool,
}
#[zbus::interface(name = "xyz.ljones.AsusArmoury")]
impl Armoury {
    #[zbus(property)]
    fn current_value(&self) -> zbus::fdo::Result<i32> {
        if self.fail {
            Err(zbus::fdo::Error::Failed(
                "Could not read current value".into(),
            ))
        } else {
            Ok(0)
        }
    }
    #[zbus(property)]
    fn set_current_value(&mut self, _v: i32) {
        self.writes.fetch_add(1, Ordering::SeqCst);
    }
    #[zbus(property)]
    fn min_value(&self) -> i32 {
        20
    }
    #[zbus(property)]
    fn max_value(&self) -> i32 {
        100
    }
    #[zbus(property)]
    fn scalar_increment(&self) -> i32 {
        5
    }
    #[zbus(property)]
    fn possible_values(&self) -> Vec<i32> {
        vec![]
    }
}
struct Bus(std::process::Child, std::path::PathBuf);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}
fn topic() -> serde_json::Value {
    bus::last("rog")
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}
fn wait(mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "topic timed out: {}", topic());
        std::thread::sleep(Duration::from_millis(20));
    }
}
#[test]
fn absent_signals_failed_reads_and_write_guards() {
    use std::io::BufRead;
    let cache = std::env::temp_dir().join(format!("aylur-rog-test-{}", std::process::id()));
    std::fs::create_dir_all(&cache).unwrap();
    let mut child = std::process::Command::new("dbus-daemon")
        .env("XDG_RUNTIME_DIR", &cache)
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut address = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    std::env::set_var("DBUS_SYSTEM_BUS_ADDRESS", address.trim());
    std::env::set_var("XDG_CACHE_HOME", &cache);
    let _bus = Bus(child, cache);
    assert_eq!(rog::read_topic(), serde_json::json!({"available":false}));
    rog::start();
    wait(|| topic()["available"] == false);
    let writes = Arc::new(AtomicUsize::new(0));
    let fan_writes = Arc::new(AtomicUsize::new(0));
    let server = Builder::address(address.trim())
        .unwrap()
        .serve_at(
            "/xyz/ljones",
            Platform {
                profile: 0,
                limit: 80,
                ppt: false,
            },
        )
        .unwrap()
        .serve_at(
            "/xyz/ljones",
            Fans {
                curve: default_curve(),
                writes: fan_writes.clone(),
            },
        )
        .unwrap()
        .serve_at("/xyz/ljones/aura/fake", Aura { brightness: 2 })
        .unwrap()
        .serve_at(
            "/xyz/ljones/asus_armoury/nv_tgp",
            Armoury {
                writes: writes.clone(),
                fail: true,
            },
        )
        .unwrap()
        .serve_at(
            "/xyz/ljones/asus_armoury/gpu_mux_mode",
            Armoury {
                writes: writes.clone(),
                fail: false,
            },
        )
        .unwrap()
        .name("xyz.ljones.Asusd")
        .unwrap()
        .build()
        .unwrap();
    wait(|| topic()["available"] == true);
    assert_eq!(topic()["profile_name"], "Equilibrado");
    assert_eq!(topic()["profiles"][0]["id"], 3);
    assert!(topic()["attrs"]["nv_tgp"]["value"].is_null());
    assert_eq!(
        topic()["keyboard"]["colour"],
        serde_json::json!([166, 0, 0])
    );
    assert_eq!(topic()["keyboard"]["brightness"], 2);
    assert_eq!(topic()["fans"][0]["pwm"][7], 255);
    assert_eq!(topic()["fans"][0]["temp"][0], 20);
    rog::command(&["fans", "true"]).unwrap();
    assert_eq!(topic()["fans"][0]["enabled"], true);
    let c = Connection::system().unwrap();
    let p = Proxy::new(
        &c,
        "xyz.ljones.Asusd",
        "/xyz/ljones/aura/fake",
        "xyz.ljones.Aura",
    )
    .unwrap();
    p.set_property("Brightness", 1u32).unwrap();
    wait(|| topic()["keyboard"]["brightness"] == 1);
    rog::command(&["brightness", "2"]).unwrap();
    assert_eq!(topic()["keyboard"]["brightness"], 2);
    rog::command(&["profile", "2"]).unwrap();
    assert_eq!(topic()["profile_name"], "Silencioso");
    assert_eq!(topic()["ppt_enabled"], false);
    rog::command(&["ppt", "true"]).unwrap();
    assert_eq!(topic()["ppt_enabled"], true);
    rog::command(&["ppt", "false"]).unwrap();
    assert_eq!(topic()["ppt_enabled"], false);
    let mut edited = topic()["fans"][0].clone();
    edited["temp"][1] = serde_json::json!(31);
    edited["pwm"][1] = serde_json::json!(35);
    let payload = edited.to_string();
    // Stale profile, unknown fan, invalid array length, non-monotonic
    // temperatures and out-of-byte-range PWM must never reach a write.
    assert!(rog::command(&["fan-curve", "0", &payload]).is_err());
    for (key, value) in [
        ("name", serde_json::json!("OTHER")),
        ("pwm", serde_json::json!([0, 1])),
        (
            "pwm",
            serde_json::json!([0, 30, 60, 90, 120, 150, 200, 256]),
        ),
        (
            "pwm",
            serde_json::json!([-1, 30, 60, 90, 120, 150, 200, 255]),
        ),
        ("temp", serde_json::json!([20, 20, 40, 50, 60, 70, 80, 90])),
        ("temp", serde_json::json!([20, 10, 40, 50, 60, 70, 80, 90])),
    ] {
        let mut invalid = edited.clone();
        invalid[key] = value;
        assert!(rog::command(&["fan-curve", "2", &invalid.to_string()]).is_err());
    }
    assert!(rog::command(&["fan-defaults", "0"]).is_err());
    assert_eq!(fan_writes.load(Ordering::SeqCst), 0);
    rog::command(&["fan-curve", "2", &payload]).unwrap();
    assert_eq!(topic()["fans"][0]["temp"][1], 31);
    assert_eq!(topic()["fans"][0]["pwm"][1], 35);
    assert_eq!(topic()["fans"][0]["enabled"], true);
    rog::command(&["fan-defaults", "2"]).unwrap();
    assert_eq!(topic()["fans"][0]["temp"][1], 30);
    assert_eq!(topic()["fans"][0]["pwm"][1], 30);
    assert_eq!(fan_writes.load(Ordering::SeqCst), 2);
    rog::command(&["charge-limit", "85"]).unwrap();
    assert_eq!(topic()["charge_limit"], 85);
    for args in [
        vec!["charge-limit", "19"],
        vec!["charge-limit", "84"],
        vec!["profile", "99"],
        vec!["attr", "gpu_mux_mode", "25"],
        vec!["attr", "dgpu_disable", "0"],
        vec!["attr", "nv_tgp", "50"],
    ] {
        assert!(rog::command(&args).is_err());
    }
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    server.release_name("xyz.ljones.Asusd").unwrap();
    wait(|| topic()["available"] == false);
    server.request_name("xyz.ljones.Asusd").unwrap();
    wait(|| topic()["available"] == true);
}
