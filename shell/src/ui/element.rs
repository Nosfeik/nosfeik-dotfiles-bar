//! Declarative UI description. Views build a tree of `Element<M>` every time
//! their state changes; the engine lays it out, paints it and maps input back
//! to messages. Everything here is plain data: no X11, no drawing.
//!
//! CONTRACT shared by the engine (ui/*) and the views (views/*). Changing a
//! public signature here breaks the other side: add, don't rename.

use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color::rgba(0, 0, 0, 0);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
    /// `0xRRGGBB`
    pub const fn hex(v: u32) -> Self {
        Self::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    /// SCSS `transparentize(c, amount)`: alpha *= (1 - amount)
    pub fn transparentize(self, amount: f32) -> Self {
        let a = (self.a as f32 * (1.0 - amount)).round().clamp(0.0, 255.0) as u8;
        Self { a, ..self }
    }
    /// SCSS `rgba(c, alpha)`
    pub fn alpha(self, alpha: f32) -> Self {
        Self { a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8, ..self }
    }
    /// SCSS `mix(self, other, weight)` where weight is the share of `self`.
    pub fn mix(self, other: Color, weight: f32) -> Self {
        let w = weight.clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f32 * w + b as f32 * (1.0 - w)).round() as u8;
        Self { r: m(self.r, other.r), g: m(self.g, other.g), b: m(self.b, other.b), a: m(self.a, other.a) }
    }
}

/// Top, right, bottom, left — like CSS.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    pub const ZERO: Edges = Edges { top: 0.0, right: 0.0, bottom: 0.0, left: 0.0 };
    pub const fn all(v: f32) -> Self {
        Self { top: v, right: v, bottom: v, left: v }
    }
    /// CSS `padding: v h`
    pub const fn vh(v: f32, h: f32) -> Self {
        Self { top: v, right: h, bottom: v, left: h }
    }
    pub const fn trbl(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self { top, right, bottom, left }
    }
}

/// Per-corner radius: top-left, top-right, bottom-right, bottom-left.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Radius {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl Radius {
    pub const fn all(v: f32) -> Self {
        Self { tl: v, tr: v, br: v, bl: v }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    pub inset: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    /// Take all the space on that axis.
    Fill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FontWeight {
    #[default]
    Normal,
    Bold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Font {
    /// 'Ubuntu Nerd Font'
    #[default]
    Sans,
    /// 'Mononoki Nerd Font'
    Mono,
    /// 'Phosphor-Bold': the line icons Ambxst uses, in the weight that matches
    /// the bar's bold text.
    Icons,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Ellipsize {
    #[default]
    None,
    End,
    Middle,
}

/// Visual style of one element. Mirrors the subset of GTK CSS Aylur's SCSS
/// uses. Size fields are logical pixels; the engine converts to device pixels.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Style {
    pub background: Option<Color>,
    pub border_width: f32,
    /// Optional per-side widths; None uses border_width on every side.
    pub border_sides: Option<Edges>,
    pub border_color: Option<Color>,
    pub radius: Radius,
    pub shadows: Vec<Shadow>,
    pub padding: Edges,
    pub margin: Edges,
    pub min_width: Option<f32>,
    pub min_height: Option<f32>,
    /// Hard size; overrides min/content size on that axis.
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub max_width: Option<f32>,
    pub max_height: Option<f32>,
    pub opacity: f32,
    // text, inherited by descendants when None
    pub color: Option<Color>,
    pub font: Option<Font>,
    pub font_size: Option<f32>,
    pub font_weight: Option<FontWeight>,
    pub text_shadow: Option<Shadow>,
    /// CSS `background-position` for Image elements, as fractions:
    /// (0,0) = left top, (1,1) = right bottom. None = center.
    pub image_position: Option<(f32, f32)>,
}

impl Style {
    pub fn borders(&self) -> Edges {
        self.border_sides.unwrap_or(Edges::all(self.border_width))
    }

    pub fn new() -> Self {
        Self { opacity: 1.0, ..Default::default() }
    }
}

/// Stable identity for engine-side state (scroll offset, text cursor, hover
/// tracking) across rebuilds of the tree.
pub type Key = Arc<str>;

pub type MsgFn<M, T> = Arc<dyn Fn(T) -> M + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollDir {
    Up,
    Down,
}

/// Keyboard input routed to a window (managed windows only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyPress {
    Escape,
    Enter,
    Up,
    Down,
    Left,
    Right,
    Tab,
    /// Shift+Tab (ISO_Left_Tab).
    BackTab,
    Backspace,
    /// Printable text already translated by xkb.
    Char(String),
    Other,
}

pub enum Kind<M> {
    /// Flex container.
    Box {
        dir: Direction,
        spacing: f32,
        /// eww/GTK `space-evenly`: children get equal share of the main axis.
        homogeneous: bool,
        children: Vec<Element<M>>,
    },
    /// GTK centerbox: start / center / end on the main axis, center stays centered.
    CenterBox {
        dir: Direction,
        start: Option<Box<Element<M>>>,
        center: Option<Box<Element<M>>>,
        end: Option<Box<Element<M>>>,
    },
    /// Children painted on top of each other (first = bottom).
    Overlay { children: Vec<Element<M>> },
    Text {
        text: String,
        ellipsize: Ellipsize,
        wrap: bool,
        /// Clockwise degrees; only 0, 90 and 270 have to be supported (vertical bar mode label).
        angle: f32,
        /// Max characters before ellipsizing (eww `:limit-width`).
        limit_chars: Option<usize>,
    },
    /// Raster or SVG file, scaled to the element size (`cover` crop when `cover`).
    Image { path: PathBuf, cover: bool },
    /// Freedesktop icon name or absolute path, resolved by the engine.
    Icon { name: String, size: f32 },
    /// Horizontal or vertical slider 0..=1.
    Slider {
        value: f32,
        dir: Direction,
        on_change: Option<MsgFn<M, f32>>,
        track: Color,
        fill: Color,
        knob: Option<Color>,
        thickness: f32,
    },
    /// Circular progress (sysprogress): `value` 0..=1, drawn as an arc starting at 12 o'clock.
    Ring {
        value: f32,
        thickness: f32,
        track: Color,
        fill: Color,
        child: Option<Box<Element<M>>>,
    },
    /// Linear progress bar 0..=1.
    Progress {
        value: f32,
        dir: Direction,
        track: Color,
        fill: Color,
        thickness: f32,
    },
    /// Single-line text entry. The engine owns cursor/selection; `value` is
    /// the source of truth and is echoed back through `on_change`.
    Input {
        key: Key,
        value: String,
        placeholder: String,
        on_change: MsgFn<M, String>,
        on_submit: Option<M>,
        autofocus: bool,
    },
    /// Vertical scroll viewport; offset kept by the engine under `key`.
    Scroll { key: Key, child: Box<Element<M>> },
    /// Takes space, draws nothing.
    Spacer,
}

pub struct Element<M> {
    pub kind: Kind<M>,
    pub style: Style,
    /// Style merged on top while the pointer is over this element
    /// (GTK `:hover`). Only fields that are Some/non-default override.
    pub hover: Option<Box<Style>>,
    /// Style merged on top while the left button is held (`:active`).
    pub pressed: Option<Box<Style>>,
    pub halign: Align,
    pub valign: Align,
    /// Grow on the parent's main axis (GTK hexpand/vexpand).
    pub expand: bool,
    pub visible: bool,
    pub on_click: Option<M>,
    pub on_right_click: Option<M>,
    pub on_middle_click: Option<M>,
    pub on_scroll: Option<MsgFn<M, ScrollDir>>,
    pub on_hover: Option<MsgFn<M, bool>>,
    /// Hover/press styles and events need identity; also used for tooltips later.
    pub key: Option<Key>,
    pub tooltip: Option<String>,
}

impl<M> Element<M> {
    pub fn new(kind: Kind<M>) -> Self {
        Self {
            kind,
            style: Style::new(),
            hover: None,
            pressed: None,
            halign: Align::Fill,
            valign: Align::Fill,
            expand: false,
            visible: true,
            on_click: None,
            on_right_click: None,
            on_middle_click: None,
            on_scroll: None,
            on_hover: None,
            key: None,
            tooltip: None,
        }
    }

    pub fn style(mut self, s: Style) -> Self {
        self.style = s;
        self
    }
    /// Edit the style in place: `.with(|s| s.padding = Edges::all(4.0))`
    pub fn with(mut self, f: impl FnOnce(&mut Style)) -> Self {
        f(&mut self.style);
        self
    }
    pub fn hover(mut self, s: Style) -> Self {
        self.hover = Some(Box::new(s));
        self
    }
    pub fn pressed(mut self, s: Style) -> Self {
        self.pressed = Some(Box::new(s));
        self
    }
    pub fn halign(mut self, a: Align) -> Self {
        self.halign = a;
        self
    }
    pub fn valign(mut self, a: Align) -> Self {
        self.valign = a;
        self
    }
    pub fn expand(mut self, e: bool) -> Self {
        self.expand = e;
        self
    }
    pub fn visible(mut self, v: bool) -> Self {
        self.visible = v;
        self
    }
    pub fn on_click(mut self, m: M) -> Self {
        self.on_click = Some(m);
        self
    }
    pub fn on_right_click(mut self, m: M) -> Self {
        self.on_right_click = Some(m);
        self
    }
    pub fn on_middle_click(mut self, m: M) -> Self {
        self.on_middle_click = Some(m);
        self
    }
    pub fn on_scroll(mut self, f: impl Fn(ScrollDir) -> M + Send + Sync + 'static) -> Self {
        self.on_scroll = Some(Arc::new(f));
        self
    }
    pub fn on_hover(mut self, f: impl Fn(bool) -> M + Send + Sync + 'static) -> Self {
        self.on_hover = Some(Arc::new(f));
        self
    }
    pub fn key(mut self, k: impl Into<Key>) -> Self {
        self.key = Some(k.into());
        self
    }
    pub fn tooltip(mut self, t: impl Into<String>) -> Self {
        self.tooltip = Some(t.into());
        self
    }
}

// ---------------------------------------------------------------- builders

pub fn row<M>(children: Vec<Element<M>>) -> Element<M> {
    Element::new(Kind::Box { dir: Direction::Row, spacing: 0.0, homogeneous: false, children })
}

pub fn column<M>(children: Vec<Element<M>>) -> Element<M> {
    Element::new(Kind::Box { dir: Direction::Column, spacing: 0.0, homogeneous: false, children })
}

/// Box with explicit options.
pub fn flex<M>(dir: Direction, spacing: f32, homogeneous: bool, children: Vec<Element<M>>) -> Element<M> {
    Element::new(Kind::Box { dir, spacing, homogeneous, children })
}

pub fn center_box<M>(
    dir: Direction,
    start: Option<Element<M>>,
    center: Option<Element<M>>,
    end: Option<Element<M>>,
) -> Element<M> {
    Element::new(Kind::CenterBox {
        dir,
        start: start.map(Box::new),
        center: center.map(Box::new),
        end: end.map(Box::new),
    })
}

pub fn overlay<M>(children: Vec<Element<M>>) -> Element<M> {
    Element::new(Kind::Overlay { children })
}

/// Text sized to its content, centered in its box (GTK label default).
pub fn text<M>(t: impl Into<String>) -> Element<M> {
    Element::new(Kind::Text { text: t.into(), ellipsize: Ellipsize::None, wrap: false, angle: 0.0, limit_chars: None })
        .halign(Align::Center)
        .valign(Align::Center)
}

pub fn text_with<M>(t: impl Into<String>, ellipsize: Ellipsize, wrap: bool, limit_chars: Option<usize>) -> Element<M> {
    Element::new(Kind::Text { text: t.into(), ellipsize, wrap, angle: 0.0, limit_chars })
        .halign(Align::Center)
        .valign(Align::Center)
}

pub fn rotated_text<M>(t: impl Into<String>, angle: f32) -> Element<M> {
    Element::new(Kind::Text { text: t.into(), ellipsize: Ellipsize::None, wrap: false, angle, limit_chars: None })
        .halign(Align::Center)
        .valign(Align::Center)
}

pub fn image<M>(path: impl Into<PathBuf>, cover: bool) -> Element<M> {
    Element::new(Kind::Image { path: path.into(), cover })
}

pub fn icon<M>(name: impl Into<String>, size: f32) -> Element<M> {
    Element::new(Kind::Icon { name: name.into(), size }).halign(Align::Center).valign(Align::Center)
}

pub fn spacer<M>() -> Element<M> {
    Element::new(Kind::Spacer).expand(true)
}

pub fn scroll<M>(key: impl Into<Key>, child: Element<M>) -> Element<M> {
    Element::new(Kind::Scroll { key: key.into(), child: Box::new(child) })
}

pub fn input<M>(
    key: impl Into<Key>,
    value: impl Into<String>,
    placeholder: impl Into<String>,
    on_change: impl Fn(String) -> M + Send + Sync + 'static,
    on_submit: Option<M>,
) -> Element<M> {
    Element::new(Kind::Input {
        key: key.into(),
        value: value.into(),
        placeholder: placeholder.into(),
        on_change: Arc::new(on_change),
        on_submit,
        autofocus: true,
    })
}

pub fn progress<M>(value: f32, dir: Direction, track: Color, fill: Color, thickness: f32) -> Element<M> {
    Element::new(Kind::Progress { value, dir, track, fill, thickness })
}

pub fn ring<M>(value: f32, thickness: f32, track: Color, fill: Color, child: Option<Element<M>>) -> Element<M> {
    Element::new(Kind::Ring { value, thickness, track, fill, child: child.map(Box::new) })
}

pub fn slider<M>(
    value: f32,
    dir: Direction,
    track: Color,
    fill: Color,
    thickness: f32,
    on_change: impl Fn(f32) -> M + Send + Sync + 'static,
) -> Element<M> {
    Element::new(Kind::Slider { value, dir, on_change: Some(Arc::new(on_change)), track, fill, knob: None, thickness })
}

impl<M> Element<M> {
    /// Spacing for Box elements; no-op on other kinds.
    pub fn spacing(mut self, v: f32) -> Self {
        if let Kind::Box { spacing, .. } = &mut self.kind {
            *spacing = v;
        }
        self
    }
    /// `space-evenly` for Box elements; no-op on other kinds.
    pub fn homogeneous(mut self, v: bool) -> Self {
        if let Kind::Box { homogeneous, .. } = &mut self.kind {
            *homogeneous = v;
        }
        self
    }
}
