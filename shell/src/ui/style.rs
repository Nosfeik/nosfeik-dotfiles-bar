//! Effective style of an element: hover/pressed merging and inherited text
//! properties.

use std::borrow::Cow;

use super::element::{Color, Edges, Element, Font, FontWeight, Radius, Shadow, Style};

/// Text properties inherited from ancestors (CSS inheritance).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inherit {
    pub color: Color,
    pub font: Font,
    pub size: f32,
    pub weight: FontWeight,
    pub shadow: Option<Shadow>,
}

impl Default for Inherit {
    /// Aylur's `* { font-size: 14px; font-family: 'Ubuntu Nerd Font' }`, fg #eee.
    fn default() -> Self {
        Self {
            color: crate::theme::fg(),
            font: Font::Sans,
            size: 14.0,
            weight: FontWeight::Normal,
            shadow: None,
        }
    }
}

impl Inherit {
    pub fn child(&self, s: &Style) -> Inherit {
        Inherit {
            // Inverse theme controls intentionally use the background as text.
            // Apply contrast correction only at an explicit color declaration;
            // descendants must preserve the resolved color of their parent.
            color: s.color.map_or(self.color, |color| {
                if s.background == Some(crate::theme::fg()) && color == crate::theme::bg() {
                    color
                } else {
                    crate::theme::readable_text(color)
                }
            }),
            font: s.font.unwrap_or(self.font),
            size: s.font_size.unwrap_or(self.size),
            weight: s.font_weight.unwrap_or(self.weight),
            shadow: s.text_shadow.or(self.shadow),
        }
    }
}

fn is_default_edges(e: &Edges) -> bool {
    *e == Edges::ZERO
}

fn is_default_radius(r: &Radius) -> bool {
    *r == Radius::default()
}

/// Merge `top` over `base`: only fields that are Some / non-default in `top`
/// override. `opacity` overrides when it is not 1.0 (nor 0.0, the value of
/// `Style::default()`), `shadows` when non-empty.
pub fn merge(base: &Style, top: &Style) -> Style {
    let mut s = base.clone();
    if top.background.is_some() {
        s.background = top.background;
    }
    if top.border_width != 0.0 {
        s.border_width = top.border_width;
    }
    if top.border_sides.is_some() {
        s.border_sides = top.border_sides;
    }
    if top.border_color.is_some() {
        s.border_color = top.border_color;
    }
    if !is_default_radius(&top.radius) {
        s.radius = top.radius;
    }
    if !top.shadows.is_empty() {
        s.shadows = top.shadows.clone();
    }
    if !is_default_edges(&top.padding) {
        s.padding = top.padding;
    }
    if !is_default_edges(&top.margin) {
        s.margin = top.margin;
    }
    macro_rules! opt {
        ($($f:ident),*) => { $( if top.$f.is_some() { s.$f = top.$f; } )* };
    }
    opt!(
        min_width,
        min_height,
        width,
        height,
        max_width,
        max_height,
        color,
        font,
        font_size,
        font_weight,
        text_shadow,
        image_position
    );
    if top.opacity != 1.0 && top.opacity != 0.0 {
        s.opacity = top.opacity;
    }
    s
}

/// Style of `el` given its interaction state.
pub fn effective<M>(el: &Element<M>, hovered: bool, pressed: bool) -> Cow<'_, Style> {
    let h = if hovered { el.hover.as_deref() } else { None };
    let p = if pressed { el.pressed.as_deref() } else { None };
    match (h, p) {
        (None, None) => Cow::Borrowed(&el.style),
        (Some(h), None) => Cow::Owned(merge(&el.style, h)),
        (None, Some(p)) => Cow::Owned(merge(&el.style, p)),
        (Some(h), Some(p)) => Cow::Owned(merge(&merge(&el.style, h), p)),
    }
}

/// GTK CSS integer sizes: preserve nonzero subpixel requests as one pixel.
pub fn css_pixel(v: f32) -> f32 {
    if v < 1.0 {
        v.ceil()
    } else {
        v.floor()
    }
}

pub fn css_edges(e: Edges) -> Edges {
    Edges::trbl(
        css_pixel(e.top),
        css_pixel(e.right),
        css_pixel(e.bottom),
        css_pixel(e.left),
    )
}

pub fn layout_style(s: &Style) -> Style {
    let mut s = s.clone();
    s.margin = css_edges(s.margin);
    s.padding = css_edges(s.padding);
    s.min_width = s.min_width.map(css_pixel);
    s.min_height = s.min_height.map(css_pixel);
    s
}
