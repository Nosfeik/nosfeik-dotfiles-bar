//! XI 2.4 workspace swipes on a separate, blocking X connection.
//!
//! A passive XI grab (GestureSwipeBegin, async, any modifier) on every root
//! makes the server deliver every touchpad swipe to us, even over apps that
//! select gestures on their own windows (Qt: Telegram). Side effect: swipes
//! with other finger counts no longer reach applications either. If another
//! client already holds that grab we fall back to a plain root selection.

use std::collections::HashMap;
use x11rb::connection::Connection;
use x11rb::protocol::xinput::{self, ConnectionExt as _, GestureSwipeEventFlags};
use x11rb::protocol::xproto::{GrabMode, GrabStatus, Window};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

pub const FINGERS: u32 = 3;
// Measured with `libinput debug-events` on the ASUF1209:00 2808:0219
// touchpad (147.5 mm wide): a 74 mm three-finger swipe adds up to ~745
// unaccelerated units, about 10 units per mm. 300 units is ~30 mm, close to
// Hyprland's default workspace_swipe_distance feel.
pub const SWIPE_THRESHOLD: f64 = 300.0;
/// Highest workspace number reachable by swiping.
pub const MAX_WORKSPACE: i64 = 10;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Direction {
    Next,
    Previous,
}

impl Direction {
    /// Adjacent workspace number, like Hyprland's workspace swipe (current ± 1,
    /// i3 creates it if empty), clamped to 1..=MAX_WORKSPACE. None at the
    /// edges and on named workspaces (i3 num -1).
    pub fn target(self, current: i64) -> Option<i64> {
        if !(1..=MAX_WORKSPACE).contains(&current) {
            return None;
        }
        let next = match self {
            Self::Next => current + 1,
            Self::Previous => current - 1,
        };
        (1..=MAX_WORKSPACE).contains(&next).then_some(next)
    }

    /// i3 command for this swipe; asks i3 for the focused workspace. Only
    /// gesture_probe prints it: the service goes through workspace::switch,
    /// which also tells picom the direction.
    pub fn command(self) -> Result<Option<String>, String> {
        let current = super::i3::focused_workspace_num()?;
        Ok(self.target(current).map(|n| format!("workspace number {n}")))
    }
}

#[derive(Default)]
struct Swipe {
    dx: f64,
    travel_y: f64,
}

impl Swipe {
    fn update(&mut self, dx: f64, dy: f64) {
        self.dx += dx;
        // Count vertical travel even if it doubles back during the swipe.
        self.travel_y += dy.abs();
    }

    fn finish(self, cancelled: bool) -> Option<Direction> {
        if cancelled || self.dx.abs() < SWIPE_THRESHOLD || self.dx.abs() < self.travel_y * 1.5 {
            return None;
        }
        // Hyprland workspace_swipe_invert defaults to true. Natural scrolling
        // only affects scroll events, not libinput gesture deltas.
        Some(if self.dx < 0.0 {
            Direction::Next
        } else {
            Direction::Previous
        })
    }
}

/// Per-device swipe recognizer; feed it every X event.
#[derive(Default)]
pub struct Swipes(HashMap<(u16, u16), Swipe>);

impl Swipes {
    fn begin(&mut self, device: (u16, u16), fingers: u32) {
        self.0.remove(&device);
        if fingers == FINGERS {
            self.0.insert(device, Swipe::default());
        }
    }

    fn update(&mut self, device: (u16, u16), fingers: u32, dx: f64, dy: f64) {
        if fingers != FINGERS {
            self.0.remove(&device);
        } else if let Some(swipe) = self.0.get_mut(&device) {
            swipe.update(dx, dy);
        }
    }

    fn end(&mut self, device: (u16, u16), fingers: u32, cancelled: bool) -> Option<Direction> {
        // Commit only at End, so a cancelled gesture never changes workspace.
        self.0
            .remove(&device)?
            .finish(cancelled || fingers != FINGERS)
    }

    pub fn event(&mut self, event: Event) -> Option<Direction> {
        match event {
            Event::XinputGestureSwipeBegin(e) => self.begin((e.deviceid, e.sourceid), e.detail),
            Event::XinputGestureSwipeUpdate(e) => self.update(
                (e.deviceid, e.sourceid),
                e.detail,
                f64::from(e.delta_unaccel_x) / 65536.0,
                f64::from(e.delta_unaccel_y) / 65536.0,
            ),
            Event::XinputGestureSwipeEnd(e) => {
                return self.end(
                    (e.deviceid, e.sourceid),
                    e.detail,
                    e.flags
                        .contains(GestureSwipeEventFlags::GESTURE_SWIPE_CANCELLED),
                )
            }
            _ => {}
        }
        None
    }
}

/// How swipes reach this client.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Capture {
    /// Passive grab on root: every swipe, whatever window is under the pointer.
    Grab,
    /// Root selection only: apps that select gestures themselves get them first.
    Select,
}

const ALL_MASTER_DEVICES: u16 = 1; // XIAllMasterDevices
const ANY_MODIFIER: u32 = 1 << 31; // XIAnyModifier

// x11rb 0.14 has the event structs, but lacks the gesture mask constants.
// Masks are arrays of 32-bit words; SwipeEnd (32) is in the SECOND word.
fn swipe_mask() -> [u32; 2] {
    [
        (1u32 << xinput::GESTURE_SWIPE_BEGIN_EVENT) | (1u32 << xinput::GESTURE_SWIPE_UPDATE_EVENT),
        1u32 << (xinput::GESTURE_SWIPE_END_EVENT - 32),
    ]
}

fn grab_swipes(conn: &RustConnection, root: Window) -> Result<(), Box<dyn std::error::Error>> {
    let reply = conn
        .xinput_xi_passive_grab_device(
            x11rb::CURRENT_TIME,
            root,
            x11rb::NONE,
            0, // detail must be 0 for gesture grabs
            ALL_MASTER_DEVICES,
            xinput::GrabType::GESTURE_SWIPE_BEGIN,
            // Async on both sides: nothing is frozen, so no XIAllowEvents.
            xinput::GrabMode22::ASYNC,
            GrabMode::ASYNC,
            xinput::GrabOwner::NO_OWNER,
            &swipe_mask(),
            &[ANY_MODIFIER],
        )?
        .reply()?;
    // The reply lists only the modifier combinations that failed.
    match reply.modifiers.first() {
        None => Ok(()),
        Some(m) if m.status == GrabStatus::ALREADY_GRABBED => {
            Err("swipe grab held by another client".into())
        }
        Some(m) => Err(format!("swipe grab failed: {:?}", m.status).into()),
    }
}

fn select_root(conn: &RustConnection, root: Window) -> Result<(), Box<dyn std::error::Error>> {
    let masks = [xinput::EventMask {
        deviceid: ALL_MASTER_DEVICES,
        mask: swipe_mask().map(Into::into).to_vec(),
    }];
    conn.xinput_xi_select_events(root, &masks)?.check()?;
    Ok(())
}

/// Negotiate XI 2.4, then grab swipes on every root, falling back to a root
/// selection (logged once). Shared with the gesture_probe example.
pub fn listen(conn: &RustConnection) -> Result<Capture, Box<dyn std::error::Error>> {
    let version = conn.xinput_xi_query_version(2, 4)?.reply()?;
    if (version.major_version, version.minor_version) < (2, 4) {
        return Err("XInput 2.4 unavailable".into());
    }
    let mut capture = Capture::Grab;
    for screen in &conn.setup().roots {
        if let Err(error) = grab_swipes(conn, screen.root) {
            if capture == Capture::Grab {
                eprintln!("aylur-shell: gestures: {error}; falling back to root selection");
            }
            capture = Capture::Select;
            select_root(conn, screen.root)?;
        }
    }
    conn.flush()?;
    Ok(capture)
}

pub fn start() {
    if std::env::var("AYLUR_SHELL_GESTURES").is_ok_and(|v| v == "0") {
        return;
    }
    std::thread::spawn(|| {
        let Ok((conn, _)) = x11rb::connect(None) else {
            return;
        };
        if listen(&conn).is_err() {
            return; // VM, older XI, or no gesture support: silently disabled.
        }
        let mut swipes = Swipes::default();
        while let Ok(event) = conn.wait_for_event() {
            let Some(direction) = swipes.event(event) else {
                continue;
            };
            let target = match direction {
                Direction::Next => super::workspace::Target::Next,
                Direction::Previous => super::workspace::Target::Prev,
            };
            let request = super::workspace::Request {
                target,
                mode: super::workspace::Mode::Switch,
                dry_run: false,
            };
            if let Err(error) = super::workspace::switch(request) {
                eprintln!("aylur-shell: gestures: {error}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const DEVICE: (u16, u16) = (2, 10);

    #[test]
    fn swipe_mask_covers_begin_update_end() {
        // Same words the server reported back for the old root selection.
        assert_eq!(swipe_mask(), [0xc000_0000, 0x0000_0001]);
    }

    #[test]
    fn targets_adjacent_workspace_number_clamped() {
        assert_eq!(Direction::Next.target(1), Some(2));
        assert_eq!(Direction::Next.target(7), Some(8));
        assert_eq!(Direction::Previous.target(7), Some(6));
        assert_eq!(Direction::Previous.target(1), None);
        assert_eq!(Direction::Next.target(MAX_WORKSPACE), None);
        assert_eq!(Direction::Next.target(-1), None); // named workspace
        assert_eq!(Direction::Previous.target(MAX_WORKSPACE + 1), None);
    }

    #[test]
    fn wire_events_use_signed_unaccelerated_fixed_point_and_cancel_flag() {
        let mut s = Swipes::default();
        let mut e = xinput::GestureSwipeBeginEvent {
            deviceid: DEVICE.0,
            sourceid: DEVICE.1,
            detail: FINGERS,
            ..Default::default()
        };
        assert_eq!(s.event(Event::XinputGestureSwipeBegin(e)), None);
        e.delta_x = 1; // Accelerated motion must not determine the direction.
        e.delta_unaccel_x = -(SWIPE_THRESHOLD as i32) * 65536;
        assert_eq!(s.event(Event::XinputGestureSwipeUpdate(e)), None);
        assert_eq!(
            s.event(Event::XinputGestureSwipeEnd(e)),
            Some(Direction::Next)
        );
        s.event(Event::XinputGestureSwipeBegin(e));
        s.event(Event::XinputGestureSwipeUpdate(e));
        e.flags = GestureSwipeEventFlags::GESTURE_SWIPE_CANCELLED;
        assert_eq!(s.event(Event::XinputGestureSwipeEnd(e)), None);
        assert_eq!(
            s.event(Event::XinputGesturePinchBegin(Default::default())),
            None
        );
        assert_eq!(
            s.event(Event::XinputGesturePinchUpdate(Default::default())),
            None
        );
        assert_eq!(
            s.event(Event::XinputGesturePinchEnd(Default::default())),
            None
        );
    }

    #[test]
    fn accumulates_unaccelerated_deltas_and_matches_directions() {
        for (sign, expected) in [(-1.0, Direction::Next), (1.0, Direction::Previous)] {
            let mut s = Swipes::default();
            s.begin(DEVICE, 3);
            for _ in 0..4 {
                s.update(DEVICE, 3, sign * SWIPE_THRESHOLD / 4.0, 2.0);
            }
            assert_eq!(s.end(DEVICE, 3, false), Some(expected));
        }
    }

    #[test]
    fn threshold_and_new_begin_reset() {
        let mut s = Swipes::default();
        s.begin(DEVICE, 3);
        s.update(DEVICE, 3, SWIPE_THRESHOLD - 0.01, 0.0);
        assert_eq!(s.end(DEVICE, 3, false), None);
        s.begin(DEVICE, 3);
        s.update(DEVICE, 3, SWIPE_THRESHOLD, 0.0);
        s.begin(DEVICE, 3);
        assert_eq!(s.end(DEVICE, 3, false), None);
    }

    #[test]
    fn rejects_vertical_diagonal_and_vertical_backtracking() {
        for dys in [
            [SWIPE_THRESHOLD, 0.0],
            [SWIPE_THRESHOLD / 2.0, -SWIPE_THRESHOLD / 2.0],
        ] {
            let mut s = Swipes::default();
            s.begin(DEVICE, 3);
            for dy in dys {
                s.update(DEVICE, 3, SWIPE_THRESHOLD / 2.0, dy);
            }
            assert_eq!(s.end(DEVICE, 3, false), None);
        }
    }

    #[test]
    fn one_switch_per_swipe_even_after_repeated_end_or_update() {
        let mut s = Swipes::default();
        s.begin(DEVICE, 3);
        s.update(DEVICE, 3, -SWIPE_THRESHOLD * 10.0, 0.0);
        assert_eq!(s.end(DEVICE, 3, false), Some(Direction::Next));
        s.update(DEVICE, 3, -SWIPE_THRESHOLD * 10.0, 0.0);
        assert_eq!(s.end(DEVICE, 3, false), None);
    }

    #[test]
    fn cancellation_discards_even_a_complete_swipe() {
        let mut s = Swipes::default();
        s.begin(DEVICE, 3);
        s.update(DEVICE, 3, SWIPE_THRESHOLD * 2.0, 0.0);
        assert_eq!(s.end(DEVICE, 3, true), None);
        assert_eq!(s.end(DEVICE, 3, false), None);
    }

    #[test]
    fn ignores_other_fingers_unstarted_events_and_other_devices() {
        let mut s = Swipes::default();
        s.begin(DEVICE, 4);
        s.update(DEVICE, 4, SWIPE_THRESHOLD * 2.0, 0.0);
        assert_eq!(s.end(DEVICE, 4, false), None);
        s.begin(DEVICE, 3);
        s.update((2, 11), 3, SWIPE_THRESHOLD, 0.0);
        assert_eq!(s.end((2, 11), 3, false), None);
        assert_eq!(s.end(DEVICE, 3, false), None);
        s.begin(DEVICE, 3);
        s.update(DEVICE, 4, SWIPE_THRESHOLD, 0.0);
        assert_eq!(s.end(DEVICE, 3, false), None);
    }
}
