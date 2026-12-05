//! Fingerprint of what a window would paint, to skip identical frames.

use std::hash::{Hash, Hasher};

use super::element::{Element, Kind};
use super::layout::child_at;
use super::state::ViewState;

/// Fx-style word hash for transient frame fingerprints (not untrusted keys).
#[derive(Default)]
struct FrameHasher(u64);
impl FrameHasher {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517cc1b727220a95);
    }
}
impl Hasher for FrameHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        // Distinguish a short tail from the same bytes followed by NULs.
        self.add(bytes.len() as u64);
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.add(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut tail = [0; 8];
            tail[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(tail));
        }
    }
    fn write_u8(&mut self, v: u8) {
        self.add(v as u64);
    }
    fn write_u16(&mut self, v: u16) {
        self.add(v as u64);
    }
    fn write_u32(&mut self, v: u32) {
        self.add(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
}

fn f(h: &mut impl Hasher, v: f32) {
    v.to_bits().hash(h);
}

fn style(h: &mut impl Hasher, s: &super::element::Style) {
    fn edges(h: &mut impl Hasher, e: super::element::Edges) {
        for v in [e.top, e.right, e.bottom, e.left] {
            f(h, v);
        }
    }
    fn shadow(h: &mut impl Hasher, s: &super::element::Shadow) {
        for v in [s.x, s.y, s.blur, s.spread] {
            f(h, v);
        }
        (s.color, s.inset).hash(h);
    }
    (
        s.background,
        s.border_color,
        s.color,
        s.font.map(|f| f as u8),
        s.font_weight.map(|f| f as u8),
    )
        .hash(h);
    for v in [
        s.border_width,
        s.radius.tl,
        s.radius.tr,
        s.radius.br,
        s.radius.bl,
        s.opacity,
    ] {
        f(h, v);
    }
    edges(h, s.padding);
    edges(h, s.margin);
    s.border_sides.is_some().hash(h);
    if let Some(e) = s.border_sides {
        edges(h, e);
    }
    for v in [
        s.min_width,
        s.min_height,
        s.width,
        s.height,
        s.max_width,
        s.max_height,
        s.font_size,
    ] {
        v.map(f32::to_bits).hash(h);
    }
    s.shadows.len().hash(h);
    for sh in &s.shadows {
        shadow(h, sh);
    }
    s.text_shadow.is_some().hash(h);
    if let Some(sh) = s.text_shadow {
        shadow(h, &sh);
    }
    s.image_position
        .map(|(x, y)| (x.to_bits(), y.to_bits()))
        .hash(h);
}

fn own<M>(el: &Element<M>, vs: &ViewState, path: &[u32], h: &mut impl Hasher, structure: bool) {
    el.visible.hash(h);
    if !el.visible {
        return;
    }
    style(h, &el.style);
    (el.halign as u8, el.valign as u8, el.expand).hash(h);
    if let Some(s) = &el.hover {
        if vs.is_hovered(path) {
            style(h, s);
        }
    }
    if let Some(s) = &el.pressed {
        if vs.is_pressed(path) {
            style(h, s);
        }
    }
    std::mem::discriminant(&el.kind).hash(h);
    match &el.kind {
        Kind::Box {
            dir,
            spacing,
            homogeneous,
            children,
        } => {
            (*dir as u8, *homogeneous).hash(h);
            if structure {
                children.len().hash(h);
            }
            f(h, *spacing);
        }
        Kind::CenterBox {
            dir,
            start,
            center,
            end,
        } => {
            (*dir as u8, start.is_some(), center.is_some(), end.is_some()).hash(h);
        }
        Kind::Overlay { children } => {
            if structure {
                children.len().hash(h);
            }
        }
        Kind::Text {
            text,
            ellipsize,
            wrap,
            angle,
            limit_chars,
        } => {
            (text, *ellipsize as u8, wrap, limit_chars).hash(h);
            f(h, *angle);
        }
        Kind::Image { path, cover } => (path, cover).hash(h),
        Kind::Icon { name, size } => {
            name.hash(h);
            f(h, *size);
        }
        Kind::Slider {
            value,
            dir,
            track,
            fill,
            knob,
            thickness,
            ..
        } => {
            (*dir as u8, track, fill, knob).hash(h);
            f(h, *value);
            f(h, *thickness);
        }
        Kind::Ring {
            value,
            thickness,
            track,
            fill,
            child,
        } => {
            (track, fill, child.is_some()).hash(h);
            f(h, *value);
            f(h, *thickness);
        }
        Kind::Progress {
            value,
            dir,
            track,
            fill,
            thickness,
        } => {
            (*dir as u8, track, fill).hash(h);
            f(h, *value);
            f(h, *thickness);
        }
        Kind::Input {
            key,
            value,
            placeholder,
            ..
        } => {
            (key, value, placeholder, vs.cursor.get(key)).hash(h);
            let focused = vs.has_focus(key);
            (focused, focused && vs.blink_on).hash(h);
        }
        Kind::Scroll { key, .. } => f(h, vs.scroll_offset(key)),
        Kind::Spacer => {}
    }
}

pub fn local_hash<M>(el: &Element<M>, vs: &ViewState, path: &[u32]) -> u64 {
    let mut h = FrameHasher::default();
    own(el, vs, path, &mut h, false);
    h.finish()
}

fn rec<M>(el: &Element<M>, vs: &ViewState, path: &mut Vec<u32>, h: &mut impl Hasher) {
    own(el, vs, path, h, true);
    if !el.visible {
        return;
    }
    let n = super::layout::child_count(el);
    for i in 0..n {
        if let Some(c) = child_at(el, i) {
            path.push(i as u32);
            rec(c, vs, path, h);
            path.pop();
        }
    }
}

/// Hash of everything that affects the pixels of `root` at `w`x`h`.
#[cfg(test)]
pub fn frame_hash<M>(root: &Element<M>, vs: &ViewState, w: u32, h: u32) -> u64 {
    frame_hash_with_path(root, vs, w, h, &mut Vec::new())
}

pub fn frame_hash_with_path<M>(
    root: &Element<M>,
    vs: &ViewState,
    w: u32,
    h: u32,
    path: &mut Vec<u32>,
) -> u64 {
    let mut hs = FrameHasher::default();
    (w, h).hash(&mut hs);
    path.clear();
    rec(root, vs, path, &mut hs);
    hs.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{column, text};
    use std::{collections::hash_map::DefaultHasher, hint::black_box, time::Instant};
    #[test]
    fn fingerprint_tracks_size_and_content() {
        let vs = ViewState::default();
        let a = text::<()>("A");
        let b = text::<()>("B");
        let nul = text::<()>("A\0");
        assert_ne!(frame_hash(&a, &vs, 10, 20), frame_hash(&nul, &vs, 10, 20));
        assert_eq!(frame_hash(&a, &vs, 10, 20), frame_hash(&a, &vs, 10, 20));
        assert_ne!(frame_hash(&a, &vs, 10, 20), frame_hash(&b, &vs, 10, 20));
        assert_ne!(frame_hash(&a, &vs, 10, 20), frame_hash(&a, &vs, 11, 20));
    }
    #[test]
    #[ignore = "microbenchmark: run in release with --ignored --nocapture"]
    fn bench_frame_hash() {
        let tree = column::<()>(
            (0..50)
                .map(|i| text(format!("Application {i}: a launcher search result")))
                .collect(),
        );
        let vs = ViewState::default();
        let mut path = Vec::new();
        let t = Instant::now();
        for _ in 0..500 {
            let mut h = DefaultHasher::new();
            (1000u32, 1000u32).hash(&mut h);
            rec(black_box(&tree), &vs, &mut path, &mut h);
            black_box(h.finish());
        }
        let old = t.elapsed();
        let t = Instant::now();
        for _ in 0..500 {
            black_box(frame_hash(black_box(&tree), &vs, 1000, 1000));
        }
        let new = t.elapsed();
        println!(
            "frame hash 50 nodes: SipHash={old:?}, Fx={new:?}, speedup={:.2}x",
            old.as_secs_f64() / new.as_secs_f64()
        );
    }
}
