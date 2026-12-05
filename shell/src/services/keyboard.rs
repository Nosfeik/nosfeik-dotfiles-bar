//! Keyboard layout and lock keys through the XKB extension (no setxkbmap,
//! no polling). The layouts are the ones configured in X
//! (`_XKB_RULES_NAMES`, e.g. "es,us"); switching locks the XKB group.

use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, ModMask,
};
use x11rb::protocol::Event;

struct State {
    layouts: Vec<String>,
    group: usize,
    caps: bool,
    num: bool,
}

static LOCK_SEQ: AtomicU64 = AtomicU64::new(0);
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn display_name(code: &str) -> String {
    let name = match code {
        "us" => "Inglés (EE. UU.)",
        "gb" => "Inglés (Reino Unido)",
        "es" => "Español",
        "latam" => "Latinoamérica",
        "pt" => "Portugués",
        "br" => "Portugués (Brasil)",
        "fr" => "Francés",
        "de" => "Alemán",
        "it" => "Italiano",
        "ru" => "Ruso",
        "hu" => "Húngaro",
        _ => return code.to_uppercase(),
    };
    name.to_string()
}

/// Two-letter label for the bar: "latam" → "LA", "us(intl)" → "US".
fn short_name(code: &str) -> String {
    let base = code.split(['(', ':']).next().unwrap_or(code);
    match base {
        "latam" => "LA".into(),
        _ => base.chars().take(2).collect::<String>().to_uppercase(),
    }
}

fn publish() {
    let guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_ref() else { return };
    let layouts: Vec<_> = st
        .layouts
        .iter()
        .enumerate()
        .map(|(index, code)| {
            json!({ "index": index, "code": code, "name": display_name(code), "active": index == st.group })
        })
        .collect();
    let layout = st.layouts.get(st.group).cloned().unwrap_or_default();
    crate::bus::publish(
        "keyboard",
        &json!({ "layout": layout, "short": short_name(&layout), "layouts": layouts, "caps": st.caps, "num": st.num }),
    );
}

/// `_XKB_RULES_NAMES` = "rules\0model\0layouts\0variants\0options\0".
fn read_layouts(conn: &impl Connection, root: u32, atom: u32) -> Vec<String> {
    let reply = conn
        .get_property(false, root, atom, AtomEnum::STRING, 0, 1024)
        .ok()
        .and_then(|c| c.reply().ok());
    let Some(reply) = reply else {
        return Vec::new();
    };
    let fields: Vec<String> = reply
        .value
        .split(|b| *b == 0)
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect();
    fields
        .get(2)
        .map(|l| {
            l.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn mods(m: ModMask) -> (bool, bool) {
    let bits = u16::from(m);
    (
        bits & u16::from(ModMask::LOCK) != 0,
        bits & u16::from(ModMask::M2) != 0,
    )
}

fn core_kbd() -> xkb::DeviceSpec {
    xkb::ID::USE_CORE_KBD.into()
}

pub fn start() {
    thread::spawn(|| loop {
        if let Err(e) = run() {
            eprintln!("aylur-shell: keyboard: {e}");
        }
        thread::sleep(Duration::from_secs(5));
    });
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    conn.xkb_use_extension(1, 0)?.reply()?;
    let rules = conn.intern_atom(false, b"_XKB_RULES_NAMES")?.reply()?.atom;
    conn.xkb_select_events(
        core_kbd(),
        xkb::EventType::from(0u16),
        xkb::EventType::STATE_NOTIFY | xkb::EventType::NEW_KEYBOARD_NOTIFY,
        xkb::MapPart::from(0u16),
        xkb::MapPart::from(0u16),
        &xkb::SelectEventsAux::new(),
    )?;
    // setxkbmap rewrites _XKB_RULES_NAMES on the root window
    conn.change_window_attributes(
        root,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    let state = conn.xkb_get_state(core_kbd())?.reply()?;
    let (caps, num) = mods(state.locked_mods);
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State {
        layouts: read_layouts(&conn, root, rules),
        group: usize::from(u8::from(state.group)),
        caps,
        num,
    });
    conn.flush()?;
    publish();

    loop {
        match conn.wait_for_event()? {
            Event::XkbStateNotify(e) => {
                let (caps, num) = mods(e.locked_mods);
                let caps_changed = {
                    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(st) = guard.as_mut() else { continue };
                    let changed = st.caps != caps;
                    st.group = usize::from(u8::from(e.group));
                    st.caps = caps;
                    st.num = num;
                    changed
                };
                if caps_changed {
                    crate::bus::publish(
                        "lock_osd",
                        &json!({"caps": caps, "num": num, "seq": LOCK_SEQ.fetch_add(1, Ordering::Relaxed) + 1}),
                    );
                }
                publish();
            }
            Event::XkbNewKeyboardNotify(_) => {
                if let Some(st) = STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    st.layouts = read_layouts(&conn, root, rules);
                }
                publish();
            }
            Event::PropertyNotify(e) if e.atom == rules => {
                if let Some(st) = STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    st.layouts = read_layouts(&conn, root, rules);
                }
                publish();
            }
            _ => {}
        }
    }
}

fn lock_group(group: usize) -> Result<(), String> {
    let (conn, _) = x11rb::connect(None).map_err(|e| e.to_string())?;
    let err = |e: &dyn std::fmt::Display| e.to_string();
    conn.xkb_use_extension(1, 0)
        .map_err(|e| err(&e))?
        .reply()
        .map_err(|e| err(&e))?;
    let none = ModMask::from(0u16);
    let group = u8::try_from(group).map_err(|e| e.to_string())?;
    let result = conn
        .xkb_latch_lock_state(
            core_kbd(),
            none,
            none,
            true,
            xkb::Group::from(group),
            none,
            false,
            0,
        )
        .map_err(|e| err(&e))?
        .check()
        .map_err(|e| err(&e));
    result
}

pub fn command(args: &[&str]) -> Result<(), String> {
    let (count, group) = {
        let guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let st = guard.as_ref().ok_or("keyboard: X keyboard not available")?;
        (st.layouts.len(), st.group)
    };
    match args {
        ["next"] if count > 1 => lock_group((group + 1) % count),
        ["next"] => Ok(()),
        ["set", index] => {
            let i: usize = index
                .parse()
                .map_err(|_| "keyboard: set expects an index")?;
            if i >= count {
                return Err("keyboard: no such layout".into());
            }
            lock_group(i)
        }
        _ => Err("keyboard: expected next | set INDEX".into()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn short_names_fit_the_bar() {
        assert_eq!(super::short_name("latam"), "LA");
        assert_eq!(super::short_name("us"), "US");
        assert_eq!(super::short_name("us(intl)"), "US");
        assert_eq!(super::short_name("es:nodeadkeys"), "ES");
    }
}
