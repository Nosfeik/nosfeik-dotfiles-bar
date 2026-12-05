//! Clipboard history. XFixes reports every new CLIPBOARD owner; the content
//! is then fetched with the regular X selection protocol (INCR included,
//! for large images). Restoring an entry hands it to `xclip`, which keeps
//! serving the selection after it is copied.
//!
//! History lives in memory only. Pinned text entries are saved to
//! ~/.cache/bar-daemon/clipboard-pins.json. Selections flagged by password
//! managers (`x-kde-passwordManagerHint`) are never recorded.

use super::util;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

const MAX_ITEMS: usize = 40;
const MAX_SHOWN: usize = 30;
const MAX_BYTES: usize = 16 << 20;
const PREVIEW_CHARS: usize = 140;

#[derive(Clone, PartialEq)]
enum Kind {
    Text,
    Image,
}

#[derive(Clone)]
struct Item {
    id: u64,
    kind: Kind,
    /// full text, or the cached PNG path for images
    data: String,
    preview: String,
    meta: String,
    time: String,
    pinned: bool,
    hash: u64,
}

#[derive(Default)]
struct History {
    items: Vec<Item>, // newest first
    next_id: u64,
    query: String,
    shown: Vec<u64>,
}

static HISTORY: Mutex<Option<History>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut History) -> R) -> R {
    let mut guard = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| {
        let mut h = History {
            next_id: 1,
            ..Default::default()
        };
        load_pins(&mut h);
        h
    }))
}

fn pins_file() -> PathBuf {
    util::cache_dir().join("clipboard-pins.json")
}

fn images_dir() -> PathBuf {
    util::cache_dir().join("clipboard")
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn load_pins(h: &mut History) {
    let texts: Vec<String> = std::fs::read(pins_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    for t in texts {
        let mut item = text_item(&t, h.next_id);
        item.pinned = true;
        item.time = "fijado".into();
        h.next_id += 1;
        h.items.push(item);
    }
}

fn save_pins(h: &History) {
    let texts: Vec<&str> = h
        .items
        .iter()
        .filter(|i| i.pinned && i.kind == Kind::Text)
        .map(|i| i.data.as_str())
        .collect();
    let _ = std::fs::create_dir_all(util::cache_dir());
    if let Ok(data) = serde_json::to_vec(&texts) {
        let _ = std::fs::write(pins_file(), data);
    }
}

fn kind_label(item: &Item) -> &'static str {
    if item.kind == Kind::Image {
        return "IMG";
    }
    let t = item.data.trim();
    if t.starts_with("http://") || t.starts_with("https://") {
        "URL"
    } else if t.len() == 7 && t.starts_with('#') && t[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        "HEX"
    } else {
        "TXT"
    }
}

/// Nerd Font (Material Design) icon for each entry type.
fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "IMG" => "\u{f02e9}", // image
        "URL" => "\u{f0339}", // link
        "HEX" => "\u{f03d8}", // palette
        _ => "\u{f09a8}",     // text
    }
}

fn text_item(text: &str, id: u64) -> Item {
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count();
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut preview: String = flat.chars().take(PREVIEW_CHARS).collect();
    if flat.chars().nth(PREVIEW_CHARS).is_some() {
        preview.push('…');
    }
    Item {
        id,
        kind: Kind::Text,
        data: text.to_string(),
        preview,
        meta: if lines > 1 {
            format!("{lines} líneas")
        } else {
            format!("{} caracteres", text.chars().count())
        },
        time: chrono::Local::now().format("%H:%M").to_string(),
        pinned: false,
        hash: hash_of(text.as_bytes()),
    }
}

fn publish() {
    let out = with(|h| {
        let needle = h.query.to_lowercase();
        let mut shown: Vec<&Item> = h
            .items
            .iter()
            .filter(|i| {
                needle.is_empty()
                    || (i.kind == Kind::Text && i.data.to_lowercase().contains(&needle))
            })
            .collect();
        shown.sort_by_key(|i| !i.pinned); // stable: pinned first, then newest
        shown.truncate(MAX_SHOWN);
        h.shown = shown.iter().map(|i| i.id).collect();
        let items: Vec<Value> = shown
            .iter()
            .map(|i| {
                json!({
                    "id": i.id,
                    "kind": kind_label(i),
                    "icon": kind_icon(kind_label(i)),
                    "preview": i.preview,
                    "meta": format!("{} · {}", i.meta, i.time),
                    "pinned": i.pinned,
                })
            })
            .collect();
        json!({ "count": h.items.len(), "items": items })
    });
    crate::bus::publish("clipboard", &out);
}

fn add(mut item: Item) {
    with(|h| {
        if let Some(pos) = h
            .items
            .iter()
            .position(|i| i.hash == item.hash && i.kind == item.kind)
        {
            // same content again: move it to the top, keep its pin
            let old = h.items.remove(pos);
            item.id = old.id;
            item.pinned = old.pinned;
        } else {
            item.id = h.next_id;
            h.next_id += 1;
        }
        h.items.insert(0, item);
        while h.items.len() > MAX_ITEMS {
            let Some(pos) = h.items.iter().rposition(|i| !i.pinned) else {
                break;
            };
            remove_files(&h.items.remove(pos));
        }
    });
    publish();
}

fn remove_files(item: &Item) {
    if item.kind == Kind::Image {
        let _ = std::fs::remove_file(&item.data);
    }
}

fn store(bytes: Vec<u8>, image: bool) {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return;
    }
    if image {
        // PNG header: width/height are big-endian u32 at bytes 16..24
        if bytes.len() < 24 || &bytes[1..4] != b"PNG" {
            return;
        }
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let hgt = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        let hash = hash_of(&bytes);
        let path = images_dir().join(format!("{hash:016x}.png"));
        if std::fs::create_dir_all(images_dir()).is_err() || std::fs::write(&path, &bytes).is_err()
        {
            return;
        }
        add(Item {
            id: 0,
            kind: Kind::Image,
            data: path.to_string_lossy().into_owned(),
            preview: format!("Imagen {w}×{hgt}"),
            meta: util::human_bytes(bytes.len() as f64),
            time: chrono::Local::now().format("%H:%M").to_string(),
            pinned: false,
            hash,
        });
    } else {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if text.trim().is_empty() {
            return;
        }
        add(text_item(&text, 0));
    }
}

// ------------------------------------------------------------ X side

type XResult<T> = Result<T, Box<dyn std::error::Error>>;
/// A read property: its type, raw bytes and the same as 32-bit values.
type Prop = (Atom, Vec<u8>, Vec<u32>);

enum Pending {
    Idle,
    Targets,
    Data(Atom),
    Incr(Atom, Vec<u8>),
}

struct Atoms {
    clipboard: Atom,
    targets: Atom,
    utf8: Atom,
    png: Atom,
    incr: Atom,
    prop: Atom,
    password_hint: Atom,
}

pub fn start() {
    thread::spawn(|| loop {
        if let Err(e) = run() {
            eprintln!("aylur-shell: clipboard: {e}");
        }
        thread::sleep(Duration::from_secs(5));
    });
}

fn request(
    conn: &impl Connection,
    win: Window,
    a: &Atoms,
    target: Atom,
) -> Result<(), Box<dyn std::error::Error>> {
    conn.convert_selection(win, a.clipboard, target, a.prop, CURRENT_TIME)?;
    conn.flush()?;
    Ok(())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let intern = |name: &[u8]| -> Result<Atom, Box<dyn std::error::Error>> {
        Ok(conn.intern_atom(false, name)?.reply()?.atom)
    };
    let a = Atoms {
        clipboard: intern(b"CLIPBOARD")?,
        targets: intern(b"TARGETS")?,
        utf8: intern(b"UTF8_STRING")?,
        png: intern(b"image/png")?,
        incr: intern(b"INCR")?,
        prop: intern(b"BAR_DAEMON_CLIP")?,
        password_hint: intern(b"x-kde-passwordManagerHint")?,
    };
    let win = conn.generate_id()?;
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        win,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        COPY_FROM_PARENT,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    conn.xfixes_query_version(5, 0)?.reply()?;
    conn.xfixes_select_selection_input(win, a.clipboard, SelectionEventMask::SET_SELECTION_OWNER)?;
    publish();
    // pick up whatever is in the clipboard already
    request(&conn, win, &a, a.targets)?;
    let mut pending = Pending::Targets;

    let read = |delete: bool| -> XResult<Prop> {
        let r = conn
            .get_property(delete, win, a.prop, AtomEnum::ANY, 0, u32::MAX / 4)?
            .reply()?;
        let atoms: Vec<u32> = r.value32().map(|v| v.collect()).unwrap_or_default();
        Ok((r.type_, r.value, atoms))
    };

    loop {
        match conn.wait_for_event()? {
            Event::XfixesSelectionNotify(e)
                if e.selection == a.clipboard && e.owner != NONE && e.owner != win =>
            {
                request(&conn, win, &a, a.targets)?;
                pending = Pending::Targets;
            }
            Event::SelectionNotify(e) if e.requestor == win => {
                if e.property == NONE {
                    pending = Pending::Idle;
                    continue;
                }
                pending = match pending {
                    Pending::Targets => {
                        let (_, _, targets) = read(true)?;
                        if targets.contains(&a.password_hint) {
                            Pending::Idle
                        } else {
                            let target = [a.utf8, a.png, u32::from(AtomEnum::STRING)]
                                .into_iter()
                                .find(|t| targets.contains(t))
                                .unwrap_or(a.utf8);
                            request(&conn, win, &a, target)?;
                            Pending::Data(target)
                        }
                    }
                    Pending::Data(target) => {
                        let (kind, value, _) = read(true)?;
                        conn.flush()?;
                        if kind == a.incr {
                            // deleting the property (done above) starts the transfer
                            Pending::Incr(target, Vec::new())
                        } else {
                            store(value, target == a.png);
                            Pending::Idle
                        }
                    }
                    other => other,
                };
            }
            Event::PropertyNotify(e)
                if e.window == win && e.atom == a.prop && e.state == Property::NEW_VALUE =>
            {
                if let Pending::Incr(target, buf) = &mut pending {
                    let (_, chunk, _) = read(true)?;
                    conn.flush()?;
                    if chunk.is_empty() {
                        let (image, data) = (*target == a.png, std::mem::take(buf));
                        pending = Pending::Idle;
                        store(data, image);
                    } else if buf.len() + chunk.len() <= MAX_BYTES {
                        buf.extend_from_slice(&chunk);
                    }
                }
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------ commands

fn copy(id: u64) -> Result<(), String> {
    let item =
        with(|h| h.items.iter().find(|i| i.id == id).cloned()).ok_or("clipboard: no such entry")?;
    match item.kind {
        Kind::Text => util::spawn_with_stdin(
            "xclip",
            &["-selection", "clipboard"],
            item.data.into_bytes(),
        ),
        Kind::Image => util::spawn(
            "xclip",
            &[
                "-selection",
                "clipboard",
                "-t",
                "image/png",
                "-i",
                &item.data,
            ],
        ),
    }
}

pub fn reset_query() {
    with(|h| h.query.clear());
    publish();
}

pub fn command(args: &[&str]) -> Result<(), String> {
    let id = |s: &str| {
        s.parse::<u64>()
            .map_err(|_| "clipboard: expected an entry id".to_string())
    };
    match args {
        ["query", text @ ..] => {
            with(|h| h.query = text.join(" ").trim().to_string());
            publish();
            Ok(())
        }
        ["copy", n] => copy(id(n)?),
        ["copy-first"] => match with(|h| h.shown.first().copied()) {
            Some(first) => copy(first),
            None => Ok(()),
        },
        ["pin", n] => {
            let n = id(n)?;
            with(|h| {
                if let Some(i) = h.items.iter_mut().find(|i| i.id == n) {
                    i.pinned = !i.pinned;
                }
                save_pins(h);
            });
            publish();
            Ok(())
        }
        ["delete", n] => {
            let n = id(n)?;
            with(|h| {
                if let Some(pos) = h.items.iter().position(|i| i.id == n) {
                    let item = h.items.remove(pos);
                    remove_files(&item);
                    if item.pinned {
                        save_pins(h);
                    }
                }
            });
            publish();
            Ok(())
        }
        ["clear"] => {
            with(|h| {
                h.items.iter().filter(|i| !i.pinned).for_each(remove_files);
                h.items.retain(|i| i.pinned);
            });
            publish();
            Ok(())
        }
        _ => Err(
            "clipboard: expected query [TEXT] | copy ID | copy-first | pin ID | delete ID | clear"
                .into(),
        ),
    }
}
