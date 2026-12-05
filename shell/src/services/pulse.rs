//! Volume through libpulse (works with PulseAudio and pipewire-pulse).
//! Event driven: a subscription on sink/source/server changes triggers a
//! re-query; nothing is polled and no `pactl` is spawned. libpulse is
//! dlopen'ed (see pulse_ffi.rs) so it is only loaded inside the daemon.

use super::pulse_ffi::{
    self as ffi, cstr, pa_context, pa_cvolume, pa_device_info, pa_server_info, Lib,
};
use serde_json::json;
use std::ffi::{c_int, c_void, CString};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const STEP: i64 = 5;
static OSD_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, PartialEq)]
enum Cmd {
    Up,
    Down,
    Set(i64),
    ToggleSinkMute,
    ToggleMicMute,
}

enum Msg {
    StateChanged,
    Refresh,
    Server {
        sink: Option<String>,
        source: Option<String>,
    },
    Sink {
        name: String,
        volume: pa_cvolume,
        mute: bool,
    },
    Source {
        name: String,
        mute: bool,
    },
    Cmd(Cmd),
}

static TX: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();

fn send(msg: Msg) {
    if let Some(tx) = TX.get() {
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(msg);
    }
}

fn parse(args: &[&str]) -> Result<Cmd, String> {
    Ok(match args {
        ["up"] => Cmd::Up,
        ["down"] => Cmd::Down,
        ["set", v] => Cmd::Set(v.parse::<f64>().map_err(|e| e.to_string())?.round() as i64),
        ["mute-toggle"] => Cmd::ToggleSinkMute,
        ["mic-toggle"] => Cmd::ToggleMicMute,
        _ => return Err("volume: expected up|down|set N|mute-toggle|mic-toggle".into()),
    })
}

pub fn command(args: &[&str]) -> Result<(), String> {
    let cmd = parse(args)?;
    let osd = matches!(cmd, Cmd::Up | Cmd::Down | Cmd::ToggleSinkMute);
    send(Msg::Cmd(cmd));
    if osd {
        crate::bus::publish(
            "osd",
            &json!({"kind": "volume", "seq": OSD_SEQ.fetch_add(1, Ordering::Relaxed) + 1}),
        );
    }
    Ok(())
}

// ------------------------------------------------ callbacks (pulse thread)

extern "C" fn on_state(_: *mut pa_context, _: *mut c_void) {
    send(Msg::StateChanged);
}

extern "C" fn on_event(_: *mut pa_context, _: u32, _: u32, _: *mut c_void) {
    send(Msg::Refresh);
}

extern "C" fn on_server(_: *mut pa_context, info: *const pa_server_info, _: *mut c_void) {
    if let Some(i) = unsafe { info.as_ref() } {
        send(Msg::Server {
            sink: unsafe { cstr(i.default_sink_name) },
            source: unsafe { cstr(i.default_source_name) },
        });
    }
}

extern "C" fn on_sink(_: *mut pa_context, info: *const pa_device_info, eol: c_int, _: *mut c_void) {
    if let (0, Some(i)) = (eol, unsafe { info.as_ref() }) {
        send(Msg::Sink {
            name: unsafe { cstr(i.name) }.unwrap_or_default(),
            volume: i.volume,
            mute: i.mute != 0,
        });
    }
}

extern "C" fn on_source(
    _: *mut pa_context,
    info: *const pa_device_info,
    eol: c_int,
    _: *mut c_void,
) {
    if let (0, Some(i)) = (eol, unsafe { info.as_ref() }) {
        send(Msg::Source {
            name: unsafe { cstr(i.name) }.unwrap_or_default(),
            mute: i.mute != 0,
        });
    }
}

// ------------------------------------------------ state

#[derive(Default)]
struct Audio {
    sink: Option<String>,
    source: Option<String>,
    volume: Option<pa_cvolume>,
    sink_mute: bool,
    mic_mute: bool,
}

fn volume_icon(level: i64, muted: bool) -> &'static str {
    if muted {
        return "󰝟";
    }
    match level {
        66.. => "󰕾",
        33..=65 => "󰖀",
        1..=32 => "󰕿",
        _ => "󰝟",
    }
}

fn percent(lib: &Lib, v: &pa_cvolume) -> i64 {
    let avg = unsafe { (lib.cvolume_avg)(v) };
    (f64::from(avg) * 100.0 / f64::from(ffi::VOLUME_NORM)).round() as i64
}

impl Audio {
    fn publish(&self, lib: &Lib) {
        let level = self.volume.as_ref().map(|v| percent(lib, v)).unwrap_or(0);
        let icon = volume_icon(level, self.sink_mute);
        let bluetooth = self.sink.as_deref().is_some_and(|s| s.contains("bluez"));
        crate::bus::publish(
            "volume",
            &json!({
                "level": level,
                "icon": icon,
                "muted": self.sink_mute,
                "type_icon": if bluetooth { "󰋋" } else { "󰓃" },
                "mute": {
                    "state": if self.mic_mute { "on" } else { "off" },
                    "icon": if self.mic_mute { "󰍭" } else { "󰍬" },
                },
            }),
        );
    }
}

/// Owned pa_context; only touched from the pulse thread with the
/// mainloop locked.
struct Ctx(*mut pa_context);

impl Ctx {
    fn connect(lib: &Lib, api: *mut ffi::pa_mainloop_api) -> Option<Ctx> {
        unsafe {
            let ctx = (lib.context_new)(api, c"aylur-shell".as_ptr());
            if ctx.is_null() {
                return None;
            }
            (lib.context_set_state_callback)(ctx, Some(on_state), null_mut());
            if (lib.context_connect)(ctx, std::ptr::null(), ffi::CONTEXT_NOFAIL, std::ptr::null())
                < 0
            {
                (lib.context_unref)(ctx);
                return None;
            }
            Some(Ctx(ctx))
        }
    }

    fn drop_with(self, lib: &Lib) {
        unsafe {
            (lib.context_set_state_callback)(self.0, None, null_mut());
            (lib.context_disconnect)(self.0);
            (lib.context_unref)(self.0);
        }
    }
}

fn unref(lib: &Lib, op: *mut ffi::pa_operation) {
    if !op.is_null() {
        unsafe { (lib.operation_unref)(op) };
    }
}

pub fn start() {
    let (tx, rx) = channel::<Msg>();
    let _ = TX.set(Mutex::new(tx));
    thread::spawn(move || {
        let Some(lib) = ffi::lib() else {
            eprintln!("aylur-shell: pulse: libpulse.so.0 not found, volume disabled");
            return;
        };
        let ml = unsafe { (lib.mainloop_new)() };
        if ml.is_null() || unsafe { (lib.mainloop_start)(ml) } < 0 {
            eprintln!("aylur-shell: pulse: cannot start mainloop");
            return;
        }
        let api = unsafe { (lib.mainloop_get_api)(ml) };
        let lock = || unsafe { (lib.mainloop_lock)(ml) };
        let unlock = || unsafe { (lib.mainloop_unlock)(ml) };

        lock();
        let mut ctx = Ctx::connect(lib, api);
        unlock();
        if ctx.is_none() {
            send(Msg::StateChanged);
        }
        let mut audio = Audio::default();

        for msg in rx {
            lock();
            match msg {
                Msg::StateChanged => {
                    let state = ctx
                        .as_ref()
                        .map(|c| unsafe { (lib.context_get_state)(c.0) });
                    match state {
                        Some(ffi::CONTEXT_READY) => {
                            if let Some(c) = &ctx {
                                unsafe {
                                    (lib.context_set_subscribe_callback)(
                                        c.0,
                                        Some(on_event),
                                        null_mut(),
                                    );
                                    let mask = ffi::SUBSCRIPTION_MASK_SINK
                                        | ffi::SUBSCRIPTION_MASK_SOURCE
                                        | ffi::SUBSCRIPTION_MASK_SERVER;
                                    unref(
                                        lib,
                                        (lib.context_subscribe)(c.0, mask, None, null_mut()),
                                    );
                                }
                            }
                            send(Msg::Refresh);
                        }
                        Some(ffi::CONTEXT_FAILED | ffi::CONTEXT_TERMINATED) | None => {
                            // server restarted or not running yet: retry later
                            if let Some(c) = ctx.take() {
                                c.drop_with(lib);
                            }
                            unlock();
                            thread::sleep(Duration::from_secs(2));
                            lock();
                            ctx = Ctx::connect(lib, api);
                            if ctx.is_none() {
                                send(Msg::StateChanged);
                            }
                        }
                        _ => {}
                    }
                }
                Msg::Refresh => {
                    if let Some(c) = &ctx {
                        unref(lib, unsafe {
                            (lib.context_get_server_info)(c.0, Some(on_server), null_mut())
                        });
                    }
                }
                Msg::Server { sink, source } => {
                    if let Some(c) = &ctx {
                        if let Some(name) = sink.as_deref().and_then(|s| CString::new(s).ok()) {
                            unref(lib, unsafe {
                                (lib.context_get_sink_info_by_name)(
                                    c.0,
                                    name.as_ptr(),
                                    Some(on_sink),
                                    null_mut(),
                                )
                            });
                        }
                        if let Some(name) = source.as_deref().and_then(|s| CString::new(s).ok()) {
                            unref(lib, unsafe {
                                (lib.context_get_source_info_by_name)(
                                    c.0,
                                    name.as_ptr(),
                                    Some(on_source),
                                    null_mut(),
                                )
                            });
                        }
                    }
                    if sink.is_none() {
                        audio.volume = None;
                    }
                    audio.sink = sink;
                    audio.source = source;
                    audio.publish(lib);
                }
                Msg::Sink { name, volume, mute } => {
                    if audio.sink.as_deref() == Some(name.as_str()) {
                        audio.volume = Some(volume);
                        audio.sink_mute = mute;
                        audio.publish(lib);
                    }
                }
                Msg::Source { name, mute } => {
                    if audio.source.as_deref() == Some(name.as_str()) {
                        audio.mic_mute = mute;
                        audio.publish(lib);
                    }
                }
                Msg::Cmd(cmd) => {
                    if let Some(c) = &ctx {
                        apply(lib, c, &audio, cmd);
                    }
                }
            }
            unlock();
        }
    });
}

fn apply(lib: &Lib, ctx: &Ctx, audio: &Audio, cmd: Cmd) {
    let name = |n: &Option<String>| n.as_deref().and_then(|s| CString::new(s).ok());
    unsafe {
        match cmd {
            Cmd::ToggleMicMute => {
                if let Some(src) = name(&audio.source) {
                    let mute = c_int::from(!audio.mic_mute);
                    unref(
                        lib,
                        (lib.context_set_source_mute_by_name)(
                            ctx.0,
                            src.as_ptr(),
                            mute,
                            None,
                            null_mut(),
                        ),
                    );
                }
            }
            Cmd::ToggleSinkMute => {
                if let Some(sink) = name(&audio.sink) {
                    let mute = c_int::from(!audio.sink_mute);
                    unref(
                        lib,
                        (lib.context_set_sink_mute_by_name)(
                            ctx.0,
                            sink.as_ptr(),
                            mute,
                            None,
                            null_mut(),
                        ),
                    );
                }
            }
            Cmd::Up | Cmd::Down | Cmd::Set(_) => {
                let (Some(sink), Some(mut cv)) = (name(&audio.sink), audio.volume) else {
                    return;
                };
                let current = percent(lib, &cv);
                let target = match cmd {
                    Cmd::Up => current + STEP,
                    Cmd::Down => current - STEP,
                    Cmd::Set(v) => v,
                    _ => current,
                }
                .clamp(0, 100);
                let raw = (target as f64 / 100.0 * f64::from(ffi::VOLUME_NORM)).round() as u32;
                let channels = usize::from(cv.channels).min(cv.values.len());
                cv.values[..channels].fill(raw);
                unref(
                    lib,
                    (lib.context_set_sink_volume_by_name)(
                        ctx.0,
                        sink.as_ptr(),
                        &cv,
                        None,
                        null_mut(),
                    ),
                );
                if audio.sink_mute && matches!(cmd, Cmd::Up) {
                    unref(
                        lib,
                        (lib.context_set_sink_mute_by_name)(
                            ctx.0,
                            sink.as_ptr(),
                            0,
                            None,
                            null_mut(),
                        ),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{command, parse, volume_icon, Cmd};

    #[test]
    fn parses_arguments() {
        assert_eq!(parse(&["up"]), Ok(Cmd::Up));
        assert_eq!(parse(&["down"]), Ok(Cmd::Down));
        assert_eq!(parse(&["set", "30"]), Ok(Cmd::Set(30)));
        assert_eq!(parse(&["set", "29.5"]), Ok(Cmd::Set(30)));
        assert_eq!(parse(&["mute-toggle"]), Ok(Cmd::ToggleSinkMute));
        assert_eq!(parse(&["mic-toggle"]), Ok(Cmd::ToggleMicMute));
        assert!(parse(&["set", "loud"]).is_err());
        for bad in [&[][..], &["set"], &["up", "1"], &["mute"]] {
            assert!(parse(bad).unwrap_err().starts_with("volume: expected"));
        }
    }

    #[test]
    fn icon_follows_level_and_mute() {
        // Codepoints, so a lost Nerd Font glyph fails here instead of passing as "".
        let cp = |s: &str| s.chars().map(|c| c as u32).collect::<Vec<_>>();
        let (muted, low, mid, high) = (vec![0xf075f], vec![0xf057f], vec![0xf0580], vec![0xf057e]);
        assert_eq!(cp(volume_icon(0, false)), muted);
        assert_eq!(cp(volume_icon(1, false)), low);
        assert_eq!(cp(volume_icon(32, false)), low);
        assert_eq!(cp(volume_icon(33, false)), mid);
        assert_eq!(cp(volume_icon(65, false)), mid);
        assert_eq!(cp(volume_icon(66, false)), high);
        assert_eq!(cp(volume_icon(150, false)), high);
        assert_eq!(cp(volume_icon(80, true)), muted);
    }

    #[test]
    fn osd_only_for_up_down_and_sink_mute() {
        // Without the pulse thread `send` is a no-op: this only checks the osd topic.
        let seq = || -> u64 {
            crate::bus::last("osd")
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .filter(|v| v["kind"] == "volume")
                .and_then(|v| v["seq"].as_u64())
                .unwrap_or(0)
        };
        let before = seq();
        command(&["set", "30"]).unwrap();
        command(&["mic-toggle"]).unwrap();
        assert_eq!(seq(), before);
        command(&["up"]).unwrap();
        assert_eq!(seq(), before + 1);
        command(&["down"]).unwrap();
        command(&["mute-toggle"]).unwrap();
        assert_eq!(seq(), before + 3);
        assert!(command(&["bogus"]).is_err());
        assert_eq!(seq(), before + 3);
    }
}
