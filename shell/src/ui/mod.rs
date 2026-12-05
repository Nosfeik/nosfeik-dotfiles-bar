//! UI engine. `element` is the declarative API (contract); everything else
//! in this module is the engine and is free to change.

pub mod element;

pub mod scale;

mod damage;
mod hash;
mod images;
mod keys;
mod layout;
mod paint;
mod state;
mod style;
mod text;
mod tooltip;
mod x11;

#[cfg(test)]
mod tests;

pub use element::*;

use std::cell::RefCell;

thread_local! {
    /// Shared fonts/images/shadow caches for offscreen rendering.
    static OFFSCREEN: RefCell<Option<layout::Ctx>> = const { RefCell::new(None) };
}

fn render_pixmap<M>(
    el: &Element<M>,
    w: u32,
    h: u32,
    pointer: Option<(f32, f32)>,
) -> Result<tiny_skia::Pixmap, String> {
    OFFSCREEN.with(|c| {
        let mut c = c.borrow_mut();
        let cx = c.get_or_insert_with(layout::Ctx::default);
        let mut vs = state::ViewState::default();
        let node = layout::Layouter::new(cx, &vs).layout(el, w as f32, h as f32);
        if let Some((x, y)) = pointer {
            vs.hover = layout::hit_test(&node, x, y);
        }
        // Hover styles may change sizes: lay out again with the hover state.
        let node = layout::Layouter::new(cx, &vs).layout(el, w as f32, h as f32);
        let mut pm = tiny_skia::Pixmap::new(w.max(1), h.max(1)).ok_or("bad size")?;
        paint::Painter::new(cx, &vs).paint_root(el, &node, &mut pm);
        cx.end_frame();
        Ok(pm)
    })
}

/// Logical border box `(x, y, w, h)` of the first element keyed `key` when
/// `el` is laid out in a `w`x`h` canvas (popups anchored to a bar button).
/// Uses the offscreen caches, at scale 1.
pub fn locate<M>(el: &Element<M>, w: f32, h: f32, key: &str) -> Option<(f32, f32, f32, f32)> {
    fn find<M>(el: &Element<M>, n: &layout::LNode, key: &str) -> Option<layout::RectF> {
        if el.key.as_deref() == Some(key) {
            return Some(n.rect);
        }
        (0..layout::child_count(el))
            .find_map(|i| find(layout::child_at(el, i)?, n.children.get(i)?, key))
    }
    OFFSCREEN.with(|c| {
        let mut c = c.borrow_mut();
        let cx = c.get_or_insert_with(layout::Ctx::default);
        let vs = state::ViewState::default();
        let node = layout::Layouter::new(cx, &vs).layout(el, w, h);
        cx.end_frame();
        find(el, &node, key).map(|r| (r.x, r.y, r.w, r.h))
    })
}

/// Render `el` laid out in a `w`x`h` transparent canvas to a PNG file.
/// Works without an X server (tests, visual checks).
pub fn render_to_png<M>(
    el: &Element<M>,
    w: u32,
    h: u32,
    path: &std::path::Path,
) -> Result<(), String> {
    render_to_png_at(el, w, h, None, path)
}

/// Like `render_to_png`, with the pointer at `pointer` (hover styles applied).
pub fn render_to_png_at<M>(
    el: &Element<M>,
    w: u32,
    h: u32,
    pointer: Option<(f32, f32)>,
    path: &std::path::Path,
) -> Result<(), String> {
    let pm = render_pixmap(el, w, h, pointer)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    pm.save_png(path).map_err(|e| e.to_string())
}

/// Render a logical canvas at an explicit scale, rasterizing text, SVGs and
/// images directly at device resolution. Pointer coordinates are physical.
pub fn render_to_png_scaled<M>(
    mut el: Element<M>,
    w: u32,
    h: u32,
    scale: scale::Scale,
    pointer: Option<(f32, f32)>,
    path: &std::path::Path,
) -> Result<(), String> {
    scale.element(&mut el);
    OFFSCREEN.with(|c| {
        let mut c = c.borrow_mut();
        c.get_or_insert_with(layout::Ctx::default).scale = scale;
    });
    let result = render_to_png_at(
        &el,
        scale.px(w as f32) as u32,
        scale.px(h as f32) as u32,
        pointer,
        path,
    );
    OFFSCREEN.with(|c| {
        if let Some(cx) = c.borrow_mut().as_mut() {
            cx.scale = scale::Scale::default();
        }
    });
    result
}

/// Where and how a window is placed. Logical coordinates are relative to monitor 0.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowKind {
    /// `_NET_WM_WINDOW_TYPE_DOCK`, override-redirect, always above.
    /// `edge` is the screen edge, `thickness` the size across it (width for a
    /// left bar, height for a top bar). Length = full edge.
    Dock { edge: Edge, thickness: u32 },
    /// Override-redirect, never focused. `rect` None = full monitor. Clicks
    /// on fully transparent pixels go to `App::on_outside_click` when
    /// `close_on_outside` (popups), or pass through when `click_through`
    /// (notifications, osd) via an X Shape input region built from the
    /// laid-out root content.
    Overlay {
        rect: Option<Rect>,
        close_on_outside: bool,
        click_through: bool,
    },
    /// Override-redirect dialog, gets keyboard focus and a keyboard grab.
    /// `rect` None = full monitor. Escape / focus-out call `App::on_outside_click`.
    Dialog { rect: Option<Rect> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowSpec {
    /// Stable id: "bar_left", "calendar", ...
    pub name: String,
    pub kind: WindowKind,
}

/// Side effects the engine performs after `update`.
pub enum Effect {
    /// Run the command line through `sh -c` detached (like eww onclick).
    Spawn(String),
    /// Re-read `App::windows()`: map new ones, unmap and cache missing ones.
    WindowsChanged,
    /// Rebuild and fully repaint all open windows after a palette change.
    Repaint,
    /// Call `App::on_timer(id)` once after `ms` milliseconds. Re-arming an id
    /// that is already pending replaces its deadline (OSD hide timers).
    Timer { id: &'static str, ms: u64 },
    /// Drop a pending timer.
    CancelTimer(&'static str),
    /// Stop the event loop.
    Quit,
}

/// Logical monitor geometry (physical size divided by scale), given to views.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Screen {
    pub width: u32,
    pub height: u32,
}

pub trait App: 'static {
    type Msg: Clone + Send + 'static;

    /// Windows that must be open right now. Called at start and after
    /// `Effect::WindowsChanged`.
    fn windows(&self) -> Vec<WindowSpec>;

    /// Build the content of one open window. Called only when the engine
    /// decides the window may have changed (after `update`/`on_topic`).
    fn view(&self, window: &str, screen: Screen) -> Element<Self::Msg>;

    fn update(&mut self, msg: Self::Msg) -> Vec<Effect>;

    /// New value of a bus topic. Return the names of windows whose content
    /// depends on it (empty = nothing to redraw).
    fn on_topic(&mut self, topic: &str, value: &serde_json::Value) -> Vec<String>;

    /// An IPC command (`aylur-shell toggle calendar`, ...). Err is sent back
    /// to the client.
    fn on_command(&mut self, args: &[String]) -> (Result<(), String>, Vec<Effect>);

    /// Click outside the content of an Overlay with close_on_outside, Escape
    /// or focus loss in a Dialog.
    fn on_outside_click(&mut self, window: &str) -> Vec<Effect>;

    /// Key press in a focused Dialog that the focused Input did not consume.
    fn on_key(&mut self, window: &str, key: KeyPress) -> Vec<Effect>;

    /// A timer armed with `Effect::Timer` expired. All open windows are
    /// re-viewed afterwards, like after `update`.
    fn on_timer(&mut self, id: &'static str) -> Vec<Effect> {
        let _ = id;
        Vec::new()
    }

    /// Effects queued by callbacks that cannot return them (`on_topic`).
    /// Drained by the engine after every batch of bus items.
    fn take_effects(&mut self) -> Vec<Effect> {
        Vec::new()
    }
}

/// Run the event loop until `Effect::Quit`. Implemented by the engine.
pub fn run<A: App>(app: A) -> Result<(), String> {
    x11::run(app)
}
