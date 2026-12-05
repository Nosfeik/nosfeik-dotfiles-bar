//! Logical-to-device conversion. Resolve the process scale once; keep all
//! layout, raster caches and input coordinates in device pixels afterwards.
use std::sync::OnceLock;

use super::{Edges, Element, Kind, Rect, Screen, Shadow, Style, WindowKind};
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale(f32);

impl Default for Scale {
    fn default() -> Self {
        Self(1.0)
    }
}

impl Scale {
    pub fn new(value: f32) -> Self {
        Self(if value.is_finite() { value.clamp(1.0, 4.0) } else { 1.0 })
    }

    /// Preserve the legacy fractional CSS behavior exactly at 1x.
    pub fn px(self, logical: f32) -> f32 {
        if self.0 == 1.0 {
            logical
        } else {
            (logical * self.0).round()
        }
    }

    pub fn screen(self, physical: Screen) -> Screen {
        Screen { width: (physical.width as f32 / self.0).round() as u32, height: (physical.height as f32 / self.0).round() as u32 }
    }

    pub(crate) fn geometry(self, kind: &WindowKind, monitor: Rect) -> Rect {
        let mut r = monitor;
        match kind {
            WindowKind::Dock { edge: super::Edge::Left, thickness } => r.w = self.px(*thickness as f32) as u32,
            WindowKind::Dock { edge: super::Edge::Top, thickness } => r.h = self.px(*thickness as f32) as u32,
            WindowKind::Overlay { rect: Some(rect), .. } | WindowKind::Dialog { rect: Some(rect) } => {
                r = Rect {
                    x: monitor.x + self.px(rect.x as f32) as i32,
                    y: monitor.y + self.px(rect.y as f32) as i32,
                    w: (self.px(rect.w as f32) as u32).max(1),
                    h: (self.px(rect.h as f32) as u32).max(1),
                };
            }
            _ => {}
        }
        r
    }

    fn edges(self, e: &mut Edges) {
        e.top = self.px(e.top);
        e.right = self.px(e.right);
        e.bottom = self.px(e.bottom);
        e.left = self.px(e.left);
    }

    fn shadow(self, s: &mut Shadow) {
        s.x = self.px(s.x);
        s.y = self.px(s.y);
        s.blur = self.px(s.blur);
        s.spread = self.px(s.spread);
    }

    fn style(self, s: &mut Style) {
        self.edges(&mut s.margin);
        self.edges(&mut s.padding);
        if let Some(e) = &mut s.border_sides {
            self.edges(e);
        }
        s.border_width = self.px(s.border_width);
        s.radius.tl = self.px(s.radius.tl);
        s.radius.tr = self.px(s.radius.tr);
        s.radius.br = self.px(s.radius.br);
        s.radius.bl = self.px(s.radius.bl);
        for shadow in &mut s.shadows {
            self.shadow(shadow);
        }
        if let Some(shadow) = &mut s.text_shadow {
            self.shadow(shadow);
        }
        for size in
            [&mut s.width, &mut s.height, &mut s.min_width, &mut s.min_height, &mut s.max_width, &mut s.max_height, &mut s.font_size]
        {
            *size = size.map(|v| self.px(v));
        }
    }

    /// Convert a newly built logical tree exactly once, before layout. Hover
    /// and pressed styles use the same conversion as the base style.
    pub(crate) fn element<M>(self, el: &mut Element<M>) {
        if self == Self::default() {
            return;
        }
        self.style(&mut el.style);
        if let Some(s) = &mut el.hover {
            self.style(s);
        }
        if let Some(s) = &mut el.pressed {
            self.style(s);
        }
        match &mut el.kind {
            Kind::Box { spacing, children, .. } => {
                *spacing = self.px(*spacing);
                for c in children {
                    self.element(c);
                }
            }
            Kind::Overlay { children } => {
                for c in children {
                    self.element(c);
                }
            }
            Kind::CenterBox { start, center, end, .. } => {
                for c in [start, center, end].into_iter().flatten() {
                    self.element(c);
                }
            }
            Kind::Ring { thickness, child, .. } => {
                *thickness = self.px(*thickness);
                if let Some(c) = child {
                    self.element(c);
                }
            }
            Kind::Scroll { child, .. } => self.element(child),
            Kind::Icon { size, .. } => *size = self.px(*size),
            Kind::Slider { thickness, .. } | Kind::Progress { thickness, .. } => *thickness = self.px(*thickness),
            _ => {}
        }
    }
}

fn resolve(env: Option<&str>, resources: &str) -> Scale {
    if let Some(value) = env {
        return Scale::new(value.trim().parse().unwrap_or(1.0));
    }
    let dpi = resources
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim() == "Xft.dpi")
        .and_then(|(_, value)| value.trim().parse::<f32>().ok());
    Scale::new(dpi.map_or(1.0, |dpi| dpi / 96.0))
}

fn resources() -> Option<String> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let atom = conn.intern_atom(true, b"RESOURCE_MANAGER").ok()?.reply().ok()?.atom;
    let reply = conn.get_property(false, root, atom, AtomEnum::STRING, 0, u32::MAX).ok()?.reply().ok()?;
    String::from_utf8(reply.value).ok()
}

/// Gap for i3 that covers `logical` px of the bar. i3 already multiplies
/// gaps by Xft.dpi/96 (libi3 `logical_px`, only from 1.25x up), so the
/// device size is divided back by i3's own factor.
pub fn i3_gap(logical: f32) -> u32 {
    let i3 = i3_factor(&resources().unwrap_or_default());
    (global().px(logical) / i3).round() as u32
}

fn i3_factor(resources: &str) -> f32 {
    let factor = resolve(None, resources).0;
    if factor < 1.25 { 1.0 } else { factor }
}

pub fn global() -> Scale {
    static SCALE: OnceLock<Scale> = OnceLock::new();
    *SCALE.get_or_init(|| {
        let env = std::env::var("AYLUR_SHELL_SCALE").ok();
        let resources = if env.is_none() { resources().unwrap_or_default() } else { String::new() };
        resolve(env.as_deref(), &resources)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i3_factor_matches_libi3() {
        assert_eq!(i3_factor(""), 1.0);
        assert_eq!(i3_factor("Xft.dpi: 110"), 1.0);
        assert_eq!(i3_factor("Xft.dpi: 154"), 154.0 / 96.0);
    }

    #[test]
    fn scale_resolution_precedence_and_clamping() {
        assert_eq!(resolve(Some("1.6"), "Xft.dpi: 192"), Scale::new(1.6));
        assert_eq!(resolve(None, "Xcursor.size: 24\nXft.dpi:\t154\n"), Scale::new(154.0 / 96.0));
        for value in ["bad", "NaN", "inf", "0.5", "-2"] {
            assert_eq!(resolve(Some(value), "Xft.dpi: 192"), Scale::default());
        }
        assert_eq!(resolve(Some("9"), ""), Scale::new(4.0));
        assert_eq!(resolve(None, "Xft.dpi: bad"), Scale::default());
        assert_eq!(resolve(None, ""), Scale::default());
    }

    #[test]
    fn scaled_geometry_and_logical_screen() {
        let scale = Scale::new(1.6);
        let monitor = Rect { x: 1920, y: 20, w: 2506, h: 1380 };
        assert_eq!(scale.screen(Screen { width: monitor.w, height: monitor.h }), Screen { width: 1566, height: 863 });
        assert_eq!(scale.geometry(&WindowKind::Dock { edge: super::super::Edge::Left, thickness: 53 }, monitor).w, 85);
        assert_eq!(scale.geometry(&WindowKind::Dock { edge: super::super::Edge::Top, thickness: 35 }, monitor).h, 56);
        let rect = Rect { x: 10, y: 20, w: 100, h: 50 };
        assert_eq!(scale.geometry(&WindowKind::Dialog { rect: Some(rect) }, monitor), Rect { x: 1936, y: 52, w: 160, h: 80 });
        assert_eq!(scale.geometry(&WindowKind::Overlay { rect: None, close_on_outside: true, click_through: false }, monitor), monitor);
    }
}
