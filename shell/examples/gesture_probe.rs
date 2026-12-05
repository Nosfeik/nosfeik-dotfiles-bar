//! Gesture probe: `DISPLAY=:0 cargo run --release --example gesture_probe -- 60`.
//! Uses the service's own capture (passive grab, or root-selection fallback)
//! and recognizer, prints the i3 command a swipe WOULD send, never sends it.
//! It can run next to the installed bar: only one client holds the grab.
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;

use aylur_shell::services::gestures::{self, Swipes};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds: u64 = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "60".into())
        .parse()?;
    let (conn, _) = x11rb::connect(None)?;
    let capture = gestures::listen(&conn)?;
    println!(
        "capture={capture:?}; threshold={} unaccelerated units; listening {seconds}s; dry run",
        gestures::SWIPE_THRESHOLD
    );
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut swipes = Swipes::default();
    let mut count = 0;
    loop {
        while let Some(event) = conn.poll_for_event()? {
            let (kind, e) = match &event {
                Event::XinputGestureSwipeBegin(e) => ("begin", e),
                Event::XinputGestureSwipeUpdate(e) => ("update", e),
                Event::XinputGestureSwipeEnd(e) => ("end", e),
                Event::Error(e) => return Err(format!("X error: {e:?}").into()),
                _ => continue,
            };
            count += 1;
            if kind != "update" {
                println!(
                    "{kind}: fingers={} device={} source={} event_window={:#x} child={:#x}",
                    e.detail, e.deviceid, e.sourceid, e.event, e.child
                );
            }
            if let Some(direction) = swipes.event(event) {
                match direction.command() {
                    Ok(Some(cmd)) => println!("swipe {direction:?} -> WOULD SEND: {cmd}"),
                    Ok(None) => println!("swipe {direction:?} -> at the edge, no command"),
                    Err(error) => println!("swipe {direction:?} -> i3 error: {error}"),
                }
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let mut fd = libc::pollfd {
            fd: conn.stream().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: fd points to one initialized pollfd; the connection owns its fd.
        if unsafe { libc::poll(&mut fd, 1, remaining.as_millis().min(1000) as i32 + 1) } < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(err.into());
            }
        }
    }
    println!("Finished: {count} swipe events in {seconds}s");
    Ok(())
}
