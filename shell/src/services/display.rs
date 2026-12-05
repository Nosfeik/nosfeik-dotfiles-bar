//! VM resolution menu. Modes and the current mode are read with RandR
//! (events, no polling); changing it runs `xrandr`. When the screen size
//! changes (from here or from VirtualBox's auto-resize) the wallpaper is
//! repainted and a screen event asks the UI to reposition its windows and
//! refresh i3 gaps. Window recreation and full-screen expose belong to UI.

use super::{util, wallpaper};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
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

fn fixed_mode() -> Option<String> {
    let s = std::fs::read_to_string(fixed_file()?).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

fn set_fixed(mode: Option<&str>) {
    let Some(f) = fixed_file() else { return };
    match mode {
        Some(m) => {
            if let Some(d) = f.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(&f, format!("{m}\n"));
        }
        None => {
            let _ = std::fs::remove_file(&f);
        }
    }
}

fn vboxclient_available() -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join("VBoxClient").is_file()))
        .unwrap_or(false)
}

/// PIDs of running `VBoxClient --vmsvga` (the auto-resize service), from /proc.
fn vmsvga_pids() -> Vec<i32> {
    std::fs::read_dir("/proc")
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
                .filter(|pid| {
                    let cmd = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
                    let args: Vec<&[u8]> = cmd.split(|b| *b == 0).collect();
                    args.first().is_some_and(|a| a.ends_with(b"VBoxClient"))
                        && args.iter().any(|a| *a == b"--vmsvga" || *a == b"--display")
                })
                .collect()
        })
        .unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;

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
    let vbox = vboxclient_available();
    let enabled = if vbox {
        !vmsvga_pids().is_empty()
    } else {
        fixed_mode().is_none()
    };
    crate::bus::publish(
        "display",
        &json!({
            "output": output,
            "current": format!("{} × {}", size.0, size.1),
            "modes": modes,
            "auto": { "available": !output.is_empty(), "enabled": enabled },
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
            set_fixed(Some(&mode.name));
            util::spawn("xrandr", &["--output", &output, "--mode", &mode.name])
        }
        ["auto-toggle"] if !vboxclient_available() => {
            // VMware (or VirtualBox without VBoxClient): "auto" means no
            // fixed resolution, so vbox-autofit follows the window again.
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
            if fixed_mode().is_some() {
                set_fixed(None);
                util::spawn("xrandr", &["--output", &output, "--preferred"])?;
            } else if let Some(cur) = current {
                set_fixed(Some(&cur));
            }
            thread::spawn(|| {
                thread::sleep(Duration::from_millis(500));
                publish();
            });
            Ok(())
        }
        ["auto-toggle"] => {
            let pids = vmsvga_pids();
            if pids.is_empty() {
                util::spawn("VBoxClient", &["--vmsvga"])?;
            } else {
                for pid in pids {
                    unsafe { libc::kill(pid, libc::SIGTERM) };
                }
            }
            thread::spawn(|| {
                thread::sleep(Duration::from_millis(500));
                publish();
            });
            Ok(())
        }
        _ => Err("display: expected set INDEX | auto-toggle".into()),
    }
}
