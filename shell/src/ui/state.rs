//! Engine-side interaction state of one window, kept across view rebuilds.

use std::collections::HashMap;

use super::element::Key;

/// Index path from the root element: child indices at each level.
/// CenterBox children are 0 = start, 1 = center, 2 = end; Ring/Scroll child is 0.
pub type Path = Vec<u32>;

#[derive(Default, Debug)]
pub struct ViewState {
    /// Deepest element under the pointer.
    pub hover: Option<Path>,
    /// Element that received the left button press (the one with a handler).
    pub pressed: Option<Path>,
    /// Vertical scroll offsets by `Scroll` key.
    pub scroll: HashMap<Key, f32>,
    /// Text cursor (char index) by `Input` key. Missing = end of value.
    pub cursor: HashMap<Key, usize>,
    /// Input with keyboard focus.
    pub focus: Option<Key>,
    /// Cursor blink phase of the focused input.
    pub blink_on: bool,
}

impl ViewState {
    pub fn is_hovered(&self, path: &[u32]) -> bool {
        self.hover.as_deref().is_some_and(|h| h.starts_with(path))
    }
    pub fn is_pressed(&self, path: &[u32]) -> bool {
        self.pressed.as_deref() == Some(path)
    }
    pub fn scroll_offset(&self, key: &Key) -> f32 {
        self.scroll.get(key).copied().unwrap_or(0.0)
    }
    pub fn has_focus(&self, key: &Key) -> bool {
        self.focus.as_ref() == Some(key)
    }
}
