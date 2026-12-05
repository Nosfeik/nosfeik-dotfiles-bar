//! Test helper: send synthetic pointer/key events to an aylur-shell window
//! (found by WM_NAME), to drive the demo under Xvfb without xdotool.
//!
//!     xpoke <window> move <x> <y>
//!     xpoke <window> click <x> <y> [button]
//!     xpoke <window> drag <x0> <y0> <x1> <y1>
//!     xpoke <window> key <keycode> [state]
//!     xpoke list

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

fn find(conn: &impl Connection, root: Window, name: &str) -> Option<Window> {
    let tree = conn.query_tree(root).ok()?.reply().ok()?;
    tree.children.into_iter().find(|&w| {
        conn.get_property(false, w, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|r| r.value == name.as_bytes())
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (conn, sn) = x11rb::connect(None).expect("connect");
    let root = conn.setup().roots[sn].root;
    if args.first().map(String::as_str) == Some("list") {
        let tree = conn.query_tree(root).unwrap().reply().unwrap();
        for w in tree.children {
            let r = conn.get_property(false, w, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256).unwrap().reply().unwrap();
            let g = conn.get_geometry(w).unwrap().reply().unwrap();
            println!("{w:#x} {:?} {}x{}+{}+{}", String::from_utf8_lossy(&r.value), g.width, g.height, g.x, g.y);
        }
        return;
    }
    let win = find(&conn, root, &args[0]).expect("window not found");
    let n = |i: usize| args.get(i).and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
    let send = |ev: &[u8; 32], mask: EventMask| {
        conn.send_event(false, win, mask, *ev).unwrap();
        conn.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(60));
    };
    let motion = |x: i16, y: i16| {
        let ev = MotionNotifyEvent {
            response_type: MOTION_NOTIFY_EVENT,
            detail: Motion::NORMAL,
            sequence: 0,
            time: 0,
            root,
            event: win,
            child: x11rb::NONE,
            root_x: x,
            root_y: y,
            event_x: x,
            event_y: y,
            state: KeyButMask::default(),
            same_screen: true,
        };
        send(&ev.into(), EventMask::POINTER_MOTION);
    };
    let button = |x: i16, y: i16, b: u8, press: bool| {
        let ev = ButtonPressEvent {
            response_type: if press { BUTTON_PRESS_EVENT } else { BUTTON_RELEASE_EVENT },
            detail: b,
            sequence: 0,
            time: 0,
            root,
            event: win,
            child: x11rb::NONE,
            root_x: x,
            root_y: y,
            event_x: x,
            event_y: y,
            state: KeyButMask::default(),
            same_screen: true,
        };
        send(&ev.into(), if press { EventMask::BUTTON_PRESS } else { EventMask::BUTTON_RELEASE });
    };
    match args[1].as_str() {
        "move" => motion(n(2), n(3)),
        "click" => {
            let b = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1);
            motion(n(2), n(3));
            button(n(2), n(3), b, true);
            button(n(2), n(3), b, false);
        }
        "drag" => {
            motion(n(2), n(3));
            button(n(2), n(3), 1, true);
            motion((n(2) + n(4)) / 2, (n(3) + n(5)) / 2);
            motion(n(4), n(5));
            button(n(4), n(5), 1, false);
        }
        "key" => {
            let ev = KeyPressEvent {
                response_type: KEY_PRESS_EVENT,
                detail: n(2) as u8,
                sequence: 0,
                time: 0,
                root,
                event: win,
                child: x11rb::NONE,
                root_x: 0,
                root_y: 0,
                event_x: 0,
                event_y: 0,
                state: KeyButMask::from(n(3) as u16),
                same_screen: true,
            };
            send(&ev.into(), EventMask::KEY_PRESS);
        }
        other => eprintln!("unknown action {other}"),
    }
}
