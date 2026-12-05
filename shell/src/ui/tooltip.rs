//! Hover lifetime and presentation shared by the X11 tooltip window.
use std::time::{Duration, Instant};

use super::element::{text_with, Color, Edges, Element, Ellipsize, Radius, Shadow};
use super::state::Path;

pub const DELAY: Duration = Duration::from_millis(600);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub window: u32,
    pub path: Path,
    pub text: String,
}

#[derive(Default)]
pub struct Hover {
    pub target: Option<Target>,
    pub deadline: Option<Instant>,
    pub pointer: (i32, i32),
}

impl Hover {
    /// Returns true when an existing popup must be removed. Motion inside the
    /// same target does not restart the timer or revive a clicked tooltip.
    pub fn update(&mut self, target: Option<Target>, now: Instant) -> bool {
        if self.target == target {
            return false;
        }
        self.deadline = target.as_ref().map(|_| now + DELAY);
        self.target = target;
        true
    }

    pub fn dismiss(&mut self) {
        self.deadline = None;
    }

    pub fn take_due(&mut self, now: Instant) -> Option<&Target> {
        if self.deadline.is_some_and(|d| d <= now) {
            self.deadline = None;
            self.target.as_ref()
        } else {
            None
        }
    }
}

pub fn element(value: &str) -> Element<()> {
    text_with(value, Ellipsize::None, true, None).with(|s| {
        s.background = Some(crate::theme::bg());
        s.radius = Radius::all(13.0);
        s.border_width = 1.0;
        s.border_color = Some(crate::theme::popover_border_color());
        s.padding = Edges::all(8.0);
        s.margin = Edges::all(4.0);
        s.shadows = vec![Shadow {
            x: 0.0,
            y: 0.0,
            blur: 3.0,
            spread: 0.0,
            color: Color::rgba(0, 0, 0, 102),
            inset: false,
        }];
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(path: Path) -> Target {
        Target {
            window: 1,
            path,
            text: "Tooltip".into(),
        }
    }

    #[test]
    fn delay_motion_dismissal_and_reentry() {
        let mut h = Hover::default();
        let now = Instant::now();
        assert!(h.update(Some(target(vec![0])), now));
        assert!(h.take_due(now + Duration::from_millis(599)).is_none());
        assert!(!h.update(Some(target(vec![0])), now + Duration::from_millis(300)));
        assert!(h.take_due(now + DELAY).is_some());
        assert!(h.deadline.is_none());
        h.dismiss();
        assert!(!h.update(Some(target(vec![0])), now + DELAY));
        assert!(h.deadline.is_none());
        assert!(h.update(None, now + DELAY));
        assert!(h.deadline.is_none());
        assert!(h.update(Some(target(vec![0])), now + DELAY));
        assert_eq!(h.deadline, Some(now + DELAY + DELAY));
        assert!(h.update(Some(target(vec![1])), now));
        assert_eq!(h.deadline, Some(now + DELAY));
    }
}
