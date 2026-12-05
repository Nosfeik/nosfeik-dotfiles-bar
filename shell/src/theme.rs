//! Aylur's SCSS (eww/scss/colors.scss, variables.scss, common.scss)
//! translated to runtime colors and style helpers. Views build on these instead
//! of hard-coding values.

#![allow(dead_code)]

use crate::ui::{Color, Edges, Radius, Shadow, Style};

// Palettes: eww/scss/colors_{dark,light}.scss at f67479b^.
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

static THEME: AtomicU8 = AtomicU8::new(Theme::Dark as u8);

pub fn current() -> Theme {
    if THEME.load(Ordering::Relaxed) == Theme::Light as u8 {
        Theme::Light
    } else {
        Theme::Dark
    }
}

/// Only the UI thread changes the theme; offscreen examples set it explicitly.
pub fn set(theme: Theme) {
    THEME.store(theme as u8, Ordering::Relaxed);
}
pub fn is_light() -> bool {
    current() == Theme::Light
}

pub fn restore() {
    let value = std::fs::read_to_string(crate::services::util::cache_dir().join("theme"))
        .ok()
        .and_then(|s| Theme::parse(s.trim()))
        .unwrap_or_default();
    set(value);
}

/// Persist before changing the live palette, so failures leave both consistent.
pub fn remember(theme: Theme) -> Result<(), String> {
    let dir = crate::services::util::cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("theme: {e}"))?;
    let pending = dir.join("theme.tmp");
    std::fs::write(&pending, format!("{}\n", theme.as_str())).map_err(|e| format!("theme: {e}"))?;
    std::fs::rename(pending, dir.join("theme")).map_err(|e| format!("theme: {e}"))?;
    set(theme);
    run_hook(theme);
    Ok(())
}

/// `$XDG_CONFIG_HOME/aylur-shell/on-theme <dark|light>`, if it exists, so other
/// programs (kitty, the shell, GTK) can follow the bar. Detached, never blocks.
fn run_hook(theme: Theme) {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::services::util::home().join(".config"));
    let hook = base.join("aylur-shell/on-theme");
    if hook.is_file() {
        if let Err(e) = crate::services::util::spawn(&hook.to_string_lossy(), &[theme.as_str()]) {
            eprintln!("aylur-shell: theme hook: {e}");
        }
    }
}

pub fn red() -> Color {
    Color::hex(if is_light() { 0xf66151 } else { 0xe67090 })
}
pub fn green() -> Color {
    Color::hex(if is_light() { 0x57e389 } else { 0x43c383 })
}
pub fn yellow() -> Color {
    Color::hex(if is_light() { 0xf6d32d } else { 0xd8e77b })
}
pub fn blue() -> Color {
    Color::hex(if is_light() { 0x62a0ea } else { 0x51a4e7 })
}
pub fn magenta() -> Color {
    Color::hex(if is_light() { 0xc061cb } else { 0x9077e7 })
}
pub fn teal() -> Color {
    Color::hex(if is_light() { 0x5bc8af } else { 0x51e6e6 })
}
pub fn orange() -> Color {
    Color::hex(if is_light() { 0xffa348 } else { 0xe79e64 })
}
pub fn bg() -> Color {
    Color::hex(if is_light() { 0xffffff } else { 0x171717 })
}
pub fn fg() -> Color {
    Color::hex(if is_light() { 0x1f1f1f } else { 0xeeeeee })
}
/// Text on an accent fill: the background color, since the accent is fg.
pub fn accent_fg() -> Color {
    bg()
}
pub fn hover_fg() -> Color {
    fg()
}
/// The bar is greys only: the accent (selection, checks, rings, sliders) is
/// the foreground color, not Aylur's blue. Warnings keep red/yellow.
pub fn accent() -> Color {
    fg()
}
pub fn destructive() -> Color {
    red()
}
pub fn success() -> Color {
    green()
}

// variables.scss
pub const WM_GAPS: f32 = 12.0;
pub const RADII: f32 = 13.0;
pub const SPACING: f32 = 8.0;
pub const WIDGET_RADIUS: f32 = RADII;
pub const BUTTON_RADIUS: f32 = RADII;
pub const PANEL_RADIUS: f32 = RADII;
pub const PANEL_BUTTON_RADIUS: f32 = RADII * 0.8;
pub const POPOVER_RADIUS: f32 = RADII * 1.8;
pub const POPOVER_PADDING: f32 = 14.0;
pub const BORDER_WIDTH: f32 = 1.0;
pub const FONT_SIZE: f32 = 14.0;

/// Margin of `.vpanel` inside the `bar_left` dock. eww's window was 69 px
/// wide (`margin: $wm_gaps` on both sides) while i3 only reserved 53 px. The
/// dock window is 61 px (views::LEFT_DOCK): 8 px on each side leave room for
/// the panel's shadow and keep the panel as wide as before (45 px).
pub fn vbar_margin() -> Edges {
    Edges::trbl(WM_GAPS, 8.0, WM_GAPS, 8.0)
}

/// Size of the bar as seen by the popups: the spacer of eww's
/// `popup_layout` (eww/yuck/widgets/popup.yuck), 69 px wide for the
/// vertical bar and 35 px high for the horizontal one.
pub const POPUP_SPACER_LEFT: f32 = 69.0;
pub const POPUP_SPACER_TOP: f32 = 35.0;

pub fn hover() -> Color {
    fg().transparentize(0.84)
}
pub fn widget_bg() -> Color {
    fg().transparentize(0.94)
}
pub fn button_bg() -> Color {
    fg().transparentize(0.92)
}
/// rgba(255, 255, 255, 0.002)
pub fn border_color() -> Color {
    Color::rgb(255, 255, 255).alpha(0.002)
}
/// rgba(255, 255, 255, 0.02)
pub fn popover_border_color() -> Color {
    Color::rgb(255, 255, 255).alpha(0.02)
}
/// 2px 2px 2px rgba(0,0,0,0.5)
pub fn text_shadow() -> Shadow {
    Shadow {
        x: 2.0,
        y: 2.0,
        blur: 2.0,
        spread: 0.0,
        color: Color::rgba(0, 0, 0, 128),
        inset: false,
    }
}

/// 1 px inset border in `color`, for views that draw their own outline.
pub fn inset_border_pub(color: Color) -> Shadow {
    inset_border(color)
}

fn inset_border(color: Color) -> Shadow {
    Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: BORDER_WIDTH,
        color,
        inset: true,
    }
}

// ---------------------------------------------------------------- mixins

/// `@include widget($radii)`
pub fn widget(radii: f32) -> Style {
    Style {
        radius: Radius::all(radii),
        color: Some(fg()),
        background: Some(widget_bg()),
        shadows: vec![inset_border(border_color())],
        ..Style::new()
    }
}

/// `@include button(...)`: (normal, hover, active) styles.
pub fn button(flat: bool, radii: f32) -> (Style, Style, Style) {
    let normal = Style {
        radius: Radius::all(radii),
        color: Some(fg()),
        background: Some(if flat {
            Color::TRANSPARENT
        } else {
            button_bg()
        }),
        shadows: if flat {
            vec![]
        } else {
            vec![inset_border(border_color())]
        },
        ..Style::new()
    };
    let hover = Style {
        background: Some(hover()),
        color: Some(hover_fg()),
        shadows: vec![inset_border(border_color())],
        ..Style::new()
    };
    let active = Style {
        background: Some(accent()),
        color: Some(accent_fg()),
        shadows: vec![inset_border(border_color())],
        ..Style::new()
    };
    (normal, hover, active)
}

/// `@include floating_widget($shadow, $padding)`
pub fn floating_widget(shadow: bool, padding: f32) -> Style {
    let mut shadows = Vec::new();
    if shadow {
        shadows.push(Shadow {
            x: 0.0,
            y: 0.0,
            blur: 5.0,
            spread: 0.0,
            color: Color::rgba(0, 0, 0, 153),
            inset: false,
        });
    }
    shadows.push(inset_border(popover_border_color()));
    Style {
        shadows,
        radius: Radius::all(POPOVER_RADIUS),
        margin: Edges::all(WM_GAPS),
        background: Some(bg()),
        color: Some(fg()),
        padding: Edges::all(padding),
        ..Style::new()
    }
}

/// Keep GNOME accents as fills; text uses an opaque, darker variant in light
/// mode. The legacy SCSS's pale accents/disabled alpha have no accessible text
/// counterpart. Check against the darkest ordinary button surface (hover over
/// widget over white); dark mode is an exact identity, including alpha.
pub fn readable_text(color: Color) -> Color {
    readable_text_for(current(), color)
}

fn readable_text_for(theme: Theme, color: Color) -> Color {
    if theme == Theme::Dark || color.a == 0 {
        return color;
    }
    let surface = Color::hex(0xcfcfcf);
    let text = color
        .mix(Color::hex(0xffffff), color.a as f32 / 255.0)
        .alpha(1.0);
    if contrast(text, surface) >= 4.5 {
        return text;
    }
    // Eight steps suffice for 8-bit channels; keep the darker endpoint.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..8 {
        let mid = (low + high) * 0.5;
        if contrast(text.mix(Color::rgb(0, 0, 0), mid), surface) >= 4.5 {
            low = mid;
        } else {
            high = mid;
        }
    }
    text.mix(Color::rgb(0, 0, 0), low)
}

fn luminance(c: Color) -> f64 {
    let linear = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// AGS variables.scss at b927f03: labels placed on a shader use the
/// background color in light mode. Normal panels continue to use `fg()`.
pub fn shader_fg() -> Color {
    if is_light() {
        bg()
    } else {
        fg()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_values_and_toggle() {
        assert_eq!(Theme::default(), Theme::Dark);
        for theme in [Theme::Dark, Theme::Light] {
            assert_eq!(Theme::parse(theme.as_str()), Some(theme));
            assert_eq!(theme.toggled().toggled(), theme);
            assert_ne!(theme.toggled(), theme);
        }
        assert_eq!(Theme::parse("toggle"), None);
        assert_eq!(Theme::parse("invalid"), None);
    }

    #[test]
    fn light_text_contrast_and_dark_identity() {
        for c in [
            0xf66151, 0x57e389, 0x62a0ea, 0xf6d32d, 0xc061cb, 0x5bc8af, 0xffa348, 0x1f1f1f,
        ] {
            for alpha in [0.1, 0.3, 0.5, 0.7, 1.0] {
                let color = Color::hex(c).alpha(alpha);
                assert_eq!(readable_text_for(Theme::Dark, color), color);
                let text = readable_text_for(Theme::Light, color);
                assert!(contrast(text, Color::hex(0xcfcfcf)) >= 4.5);
                assert!(contrast(text, Color::hex(0xffffff)) >= 4.5);
            }
        }
        assert_eq!(
            readable_text_for(Theme::Light, Color::TRANSPARENT),
            Color::TRANSPARENT
        );
    }
}
