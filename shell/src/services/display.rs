//! VM resolution menu. Modes and the current mode are read with RandR
//! (events, no polling); VM changes use `vm-resolution`. When the screen size
//! changes (from here or from VirtualBox's auto-resize) the wallpaper is
//! repainted and a screen event asks the UI to reposition its windows and
//! refresh i3 gaps. Window recreation and full-screen expose belong to UI.

use super::{util, wallpaper};
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::Event;

const MAX_MODES: usize = 14;

#[derive(Clone)]
struct Mode {
    name: String,
    w: u16,
    h: u16,
}

#[derive(Default)]
struct State {
    output: String,
    modes: Vec<Mode>,
    size: (u16, u16),
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static RESIZE_GEN: AtomicU64 = AtomicU64::new(0);

/// Fixed resolution chosen in the menu (e.g. "1920x1200"). While it exists,
/// vbox-autofit and the i3 start chain use it instead of the window size;
/// without it the VM follows the VirtualBox/VMware window (`--preferred`).
fn fixed_file() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .map(|h| std::path::PathBuf::from(h).join(".config/i3-local/resolution"))
}

/// Match `vm-resolution status` (`test -s`), without starting a process.
fn auto_enabled(file: &Path) -> bool {
    !file.metadata().is_ok_and(|m| m.len() > 0)
}

fn set_fixed(file: &Path, mode: Option<&str>) -> Result<(), String> {
    let result = match mode {
        Some(m) => {
            if let Some(d) = file.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::write(file, format!("{m}\n"))
        }
        None => match std::fs::remove_file(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        },
    };
    result.map_err(|e| format!("display: {}: {e}", file.display()))
}

fn vm_hardware(product: &str, vendor: &str) -> bool {
    [product, vendor].iter().any(|s| {
        let s = s.to_ascii_lowercase();
        s.contains("virtualbox") || s.contains("vmware") || s.contains("innotek")
    })
}

fn in_vm() -> bool {
    static VM: OnceLock<bool> = OnceLock::new();
    *VM.get_or_init(|| {
        let dmi = Path::new("/sys/class/dmi/id");
        vm_hardware(
            &std::fs::read_to_string(dmi.join("product_name")).unwrap_or_default(),
            &std::fs::read_to_string(dmi.join("sys_vendor")).unwrap_or_default(),
        )
    })
}

#[derive(Clone, Copy)]
enum Policy<'a> {
    Auto,
    Fixed(Option<&'a str>),
}

/// Script completion precedes publication, including when RandR emits no event.
/// Only old installs without the script use the direct file/xrandr fallback.
fn apply_policy(
    file: &Path,
    output: &str,
    current: Option<&str>,
    policy: Policy<'_>,
    mut run: impl FnMut(&Path, &[&str]) -> Result<(), String>,
) -> Result<(), String> {
    let script = file
        .parent()
        .ok_or("display: no config directory")?
        .join("bin/vm-resolution");
    if script.is_file() {
        return match policy {
            Policy::Auto => run(&script, &["auto"]),
            Policy::Fixed(None) => run(&script, &["fixed"]),
            Policy::Fixed(Some(mode)) => run(&script, &["fixed", mode]),
        };
    }
    match policy {
        Policy::Auto => {
            set_fixed(file, None)?;
            run(Path::new("xrandr"), &["--output", output, "--preferred"])
        }
        Policy::Fixed(mode) => {
            let mode = mode.or(current).ok_or("display: no current mode")?;
            set_fixed(file, Some(mode))?;
            if matches!(policy, Policy::Fixed(Some(_))) {
                run(Path::new("xrandr"), &["--output", output, "--mode", mode])?;
            }
            Ok(())
        }
    }
}

fn change_policy(output: &str, current: Option<&str>, policy: Policy<'_>) -> Result<(), String> {
    let file = fixed_file().ok_or("display: HOME not set")?;
    apply_policy(&file, output, current, policy, |program, args| {
        let status = std::process::Command::new(program)
            .args(args)
            .status()
            .map_err(|e| format!("display: {}: {e}", program.display()))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("display: {}: {status}", program.display()))
        }
    })
}

fn read(conn: &impl Connection, root: u32) -> Option<State> {
    let res = conn
        .randr_get_screen_resources_current(root)
        .ok()?
        .reply()
        .ok()?;
    // mode names are concatenated in `names`, in the order of `modes`
    let mut offset = 0usize;
    let mut names = std::collections::HashMap::new();
    for m in &res.modes {
        let len = usize::from(m.name_len);
        let name = String::from_utf8_lossy(res.names.get(offset..offset + len)?).into_owned();
        offset += len;
        names.insert(m.id, (name, m.width, m.height));
    }
    for output in &res.outputs {
        let info = conn
            .randr_get_output_info(*output, res.config_timestamp)
            .ok()?
            .reply()
            .ok()?;
        if info.connection != randr::Connection::CONNECTED || info.crtc == 0 {
            continue;
        }
        let crtc = conn
            .randr_get_crtc_info(info.crtc, res.config_timestamp)
            .ok()?
            .reply()
            .ok()?;
        let mut modes: Vec<Mode> = Vec::new();
        for id in &info.modes {
            if let Some((name, w, h)) = names.get(id) {
                if !modes.iter().any(|m| m.w == *w && m.h == *h) {
                    modes.push(Mode {
                        name: name.clone(),
                        w: *w,
                        h: *h,
                    });
                }
            }
        }
        let preferred: Vec<_> = info
            .modes
            .iter()
            .take(usize::from(info.num_preferred))
            .filter_map(|id| names.get(id).map(|(_, w, h)| (*w, *h)))
            .collect();
        retain_modes(&mut modes, (crtc.width, crtc.height), &preferred);
        return Some(State {
            output: String::from_utf8_lossy(&info.name).into_owned(),
            modes,
            size: (crtc.width, crtc.height),
        });
    }
    None
}

/// Keep the area order and the menu bound, reserving slots for active/preferred
/// resolutions even when a VM advertises many larger synthetic modes.
fn retain_modes(modes: &mut Vec<Mode>, current: (u16, u16), preferred: &[(u16, u16)]) {
    modes.sort_by_key(|m| std::cmp::Reverse(u32::from(m.w) * u32::from(m.h)));
    let mut keep = vec![false; modes.len()];
    let mut count = 0;
    for size in std::iter::once(&current).chain(preferred) {
        if let Some(i) = modes.iter().position(|m| (m.w, m.h) == *size) {
            if !keep[i] && count < MAX_MODES {
                keep[i] = true;
                count += 1;
            }
        }
    }
    for k in &mut keep {
        if count == MAX_MODES {
            break;
        }
        if !*k {
            *k = true;
            count += 1;
        }
    }
    let mut i = 0;
    modes.retain(|_| {
        let selected = keep[i];
        i += 1;
        selected
    });
}


fn publish() {
    let guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.as_ref();
    let (output, size) = st.map(|s| (s.output.clone(), s.size)).unwrap_or_default();
    let modes: Vec<_> = st
        .map(|s| s.modes.as_slice())
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(index, m)| {
            json!({
                "index": index,
                "res": format!("{} × {}", m.w, m.h),
                "current": (m.w, m.h) == size,
                // proportional outline for the row icon (max 24px wide)
                "w": format!("{}px", (24 * u32::from(m.w) / 1920).clamp(10, 24)),
                "h": format!("{}px", (24 * u32::from(m.h) / 1920).clamp(6, 16)),
            })
        })
        .collect();
    drop(guard);
    let enabled = fixed_file().is_none_or(|f| auto_enabled(&f));
    crate::bus::publish(
        "display",
        &json!({
            "output": output,
            "current": format!("{} × {}", size.0, size.1),
            "modes": modes,
            "auto": { "available": in_vm() && !output.is_empty(), "enabled": enabled },
        }),
    );
}

pub fn start() {
    thread::spawn(|| loop {
        if let Err(e) = run() {
            eprintln!("aylur-shell: display: {e}");
        }
        thread::sleep(Duration::from_secs(5));
    });
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    conn.randr_query_version(1, 5)?.reply()?;
    conn.randr_select_input(
        root,
        randr::NotifyMask::SCREEN_CHANGE
            | randr::NotifyMask::OUTPUT_CHANGE
            | randr::NotifyMask::CRTC_CHANGE,
    )?;
    conn.flush()?;
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = read(&conn, root);
    publish();
    loop {
        match conn.wait_for_event()? {
            Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => {
                let new = read(&conn, root);
                let resized = {
                    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    let old = guard.as_ref().map(|s| s.size);
                    let resized = new.as_ref().map(|s| s.size) != old;
                    *guard = new;
                    resized
                };
                publish();
                if resized {
                    screen_changed_later();
                }
            }
            _ => {}
        }
    }
}

/// Screen size changes come in bursts (VirtualBox resizes step by step):
/// reopen the bar once things settle.
fn screen_changed_later() {
    let generation = RESIZE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(800));
        if RESIZE_GEN.load(Ordering::SeqCst) == generation {
            wallpaper::repaint();
            let size = STATE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|s| s.size)
                .unwrap_or_default();
            crate::bus::publish(
                "screen",
                &json!({"width": size.0, "height": size.1, "seq": generation}),
            );
        }
    });
}

/// Refresh the auto-resize state (it lives outside X) before the menu opens.
pub fn refresh() {
    thread::spawn(publish);
}

pub fn command(args: &[&str]) -> Result<(), String> {
    match args {
        ["set", index] => {
            let i: usize = index.parse().map_err(|_| "display: set expects an index")?;
            let (output, mode) = {
                let guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
                let st = guard.as_ref().ok_or("display: RandR not available")?;
                (
                    st.output.clone(),
                    st.modes.get(i).cloned().ok_or("display: no such mode")?,
                )
            };
            if in_vm() {
                change_policy(&output, None, Policy::Fixed(Some(&mode.name)))?;
                publish();
                Ok(())
            } else {
                // Keep the laptop's resolution selection behavior.
                if let Some(file) = fixed_file() {
                    set_fixed(&file, Some(&mode.name))?;
                }
                util::spawn("xrandr", &["--output", &output, "--mode", &mode.name])
            }
        }
        ["auto-toggle"] if in_vm() => {
            let (output, current) = {
                let guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
                let st = guard.as_ref().ok_or("display: RandR not available")?;
                let cur = st
                    .modes
                    .iter()
                    .find(|m| (m.w, m.h) == st.size)
                    .map(|m| m.name.clone());
                (st.output.clone(), cur)
            };
            let file = fixed_file().ok_or("display: HOME not set")?;
            let policy = if auto_enabled(&file) {
                Policy::Fixed(None)
            } else {
                Policy::Auto
            };
            change_policy(&output, current.as_deref(), policy)?;
            publish();
            Ok(())
        }
        _ => Err("display: expected set INDEX | auto-toggle".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Config(std::path::PathBuf);

    impl Config {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "aylur-display-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self) -> std::path::PathBuf {
            self.0.join("resolution")
        }
    }

    impl Drop for Config {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn auto_state_matches_script_status_without_clients() {
        let config = Config::new();
        let file = config.file();
        assert!(auto_enabled(&file));
        std::fs::write(&file, "").unwrap();
        assert!(auto_enabled(&file));
        for contents in ["1920x1200\n", " \n", "custom-mode"] {
            std::fs::write(&file, contents).unwrap();
            assert!(!auto_enabled(&file));
        }
        set_fixed(&file, None).unwrap();
        assert!(auto_enabled(&file));
    }

    #[test]
    fn toggle_hardware_includes_both_guests_and_excludes_laptop() {
        assert!(vm_hardware("VirtualBox\n", "Oracle Corporation"));
        assert!(vm_hardware("", "innotek GmbH"));
        assert!(vm_hardware("VMware Virtual Platform", "VMware, Inc."));
        assert!(!vm_hardware("ROG Zephyrus G14", "ASUSTeK COMPUTER INC."));
        assert!(!vm_hardware("", ""));
    }

    #[test]
    fn installed_script_handles_auto_current_and_selected_mode() {
        let config = Config::new();
        let script = config.0.join("bin/vm-resolution");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "fixture").unwrap();
        for (policy, expected) in [
            (Policy::Auto, vec!["auto"]),
            (Policy::Fixed(None), vec!["fixed"]),
            (Policy::Fixed(Some("1920x1200")), vec!["fixed", "1920x1200"]),
        ] {
            let mut calls = 0;
            apply_policy(
                &config.file(),
                "Virtual-1",
                None,
                policy,
                |program, args| {
                    assert_eq!(program, script);
                    assert_eq!(args, expected);
                    calls += 1;
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(calls, 1);
            assert!(!config.file().exists());
        }
        // A broken installed script must surface its error, not alter policy.
        set_fixed(&config.file(), Some("custom-mode")).unwrap();
        let result = apply_policy(&config.file(), "Virtual-1", None, Policy::Auto, |_, _| {
            Err("script failed".into())
        });
        assert_eq!(result, Err("script failed".into()));
        assert!(!auto_enabled(&config.file()));
    }

    #[test]
    fn old_install_fallback_persists_current_selects_mode_and_clears_fixed() {
        let config = Config::new();
        let file = config.file();
        // Current mode need not be in the menu's shortened list.
        apply_policy(
            &file,
            "Virtual1",
            Some("custom-current"),
            Policy::Fixed(None),
            |_, _| panic!("freezing current mode requires no xrandr"),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "custom-current\n");
        assert!(!auto_enabled(&file));
        apply_policy(
            &file,
            "Virtual1",
            None,
            Policy::Fixed(Some("1920x1200")),
            |program, args| {
                assert_eq!(program, Path::new("xrandr"));
                assert_eq!(args, ["--output", "Virtual1", "--mode", "1920x1200"]);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "1920x1200\n");
        apply_policy(&file, "Virtual1", None, Policy::Auto, |program, args| {
            assert_eq!(program, Path::new("xrandr"));
            assert_eq!(args, ["--output", "Virtual1", "--preferred"]);
            assert!(!file.exists());
            Ok(())
        })
        .unwrap();
        assert!(auto_enabled(&file));
        assert!(
            apply_policy(&file, "Virtual1", None, Policy::Fixed(None), |_, _| panic!(
                "missing current mode"
            ))
            .is_err()
        );
        assert!(auto_enabled(&file));
    }

    #[test]
    fn mode_limit_keeps_small_current_and_preferred_in_area_order() {
        let mut modes: Vec<_> = (1..=25)
            .map(|n| Mode {
                name: n.to_string(),
                w: n * 100,
                h: 800,
            })
            .collect();
        retain_modes(&mut modes, (300, 800), &[(200, 800)]);
        assert_eq!(modes.len(), MAX_MODES);
        assert!(modes.iter().any(|m| m.w == 300));
        assert!(modes.iter().any(|m| m.w == 200));
        assert!(modes.windows(2).all(|p| p[0].w >= p[1].w));
        assert_eq!(modes[0].w, 2500);
    }

    #[test]
    fn mode_limit_handles_overlap_missing_and_short_lists() {
        for count in [0, 3, 25] {
            let mut modes: Vec<_> = (1..=count)
                .map(|n| Mode {
                    name: n.to_string(),
                    w: n * 100,
                    h: 800,
                })
                .collect();
            retain_modes(&mut modes, (100, 800), &[(100, 800), (99, 99)]);
            assert_eq!(modes.len(), usize::from(count).min(MAX_MODES));
            if count > 0 {
                assert!(modes.iter().any(|m| m.w == 100));
            }
        }
    }
}
