//! Painting a laid-out tree with tiny-skia.

use std::collections::HashMap;

use tiny_skia::{
    BlendMode, FillRule, FilterQuality, LineCap, Mask, Paint, Path, PathBuilder, Pattern, Pixmap,
    PixmapPaint, SpreadMode, Stroke, Transform,
};

use super::element::{Color, Direction, Element, Kind, Radius, Shadow, Style};
use super::layout::{child_at, display_text, is_vertical, knob_size, Ctx, LNode, RectF};
use super::state::{Path as ElPath, ViewState};
use super::style::{effective, Inherit};
use super::text::TextSpec;

fn sk(c: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a)
}

fn solid(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(sk(c));
    p.anti_alias = true;
    p
}

/// Paint that fills with `src` placed at (x, y) in target pixels.
fn pattern(src: &Pixmap, x: f32, y: f32) -> Paint<'_> {
    Paint {
        shader: Pattern::new(
            src.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Nearest,
            1.0,
            Transform::from_translate(x, y),
        ),
        anti_alias: true,
        ..Default::default()
    }
}

fn clamp_radius(r: Radius, w: f32, h: f32) -> Radius {
    let m = (w.min(h) / 2.0).max(0.0);
    Radius {
        tl: r.tl.clamp(0.0, m),
        tr: r.tr.clamp(0.0, m),
        br: r.br.clamp(0.0, m),
        bl: r.bl.clamp(0.0, m),
    }
}

/// Rounded rectangle path with per-corner radii.
pub fn rrect(r: RectF, rad: Radius) -> Option<Path> {
    let rad = clamp_radius(rad, r.w, r.h);
    rrect_xy(r, rad, rad)
}

// Unequal border widths need elliptical inner corners.
fn rrect_xy(r: RectF, mut rx: Radius, mut ry: Radius) -> Option<Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    for (x, y) in [
        (&mut rx.tl, &mut ry.tl),
        (&mut rx.tr, &mut ry.tr),
        (&mut rx.br, &mut ry.br),
        (&mut rx.bl, &mut ry.bl),
    ] {
        *x = x.clamp(0.0, r.w / 2.0);
        *y = y.clamp(0.0, r.h / 2.0);
        if *x == 0.0 || *y == 0.0 {
            *x = 0.0;
            *y = 0.0;
        }
    }
    const K: f32 = 0.447_715; // 1 - 0.552285 (cubic circle approximation)
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rx.tl, y0);
    pb.line_to(x1 - rx.tr, y0);
    if rx.tr > 0.0 && ry.tr > 0.0 {
        pb.cubic_to(x1 - rx.tr * K, y0, x1, y0 + ry.tr * K, x1, y0 + ry.tr);
    }
    pb.line_to(x1, y1 - ry.br);
    if rx.br > 0.0 && ry.br > 0.0 {
        pb.cubic_to(x1, y1 - ry.br * K, x1 - rx.br * K, y1, x1 - rx.br, y1);
    }
    pb.line_to(x0 + rx.bl, y1);
    if rx.bl > 0.0 && ry.bl > 0.0 {
        pb.cubic_to(x0 + rx.bl * K, y1, x0, y1 - ry.bl * K, x0, y1 - ry.bl);
    }
    pb.line_to(x0, y0 + ry.tl);
    if rx.tl > 0.0 && ry.tl > 0.0 {
        pb.cubic_to(x0, y0 + ry.tl * K, x0 + rx.tl * K, y0, x0 + rx.tl, y0);
    }
    pb.close();
    pb.finish()
}

fn push_rrect(pb: &mut PathBuilder, r: RectF, rad: Radius) {
    if let Some(p) = rrect(r, rad) {
        pb.push_path(&p);
    }
}

fn shrink_radius(r: Radius, by: f32) -> Radius {
    Radius {
        tl: (r.tl - by).max(0.0),
        tr: (r.tr - by).max(0.0),
        br: (r.br - by).max(0.0),
        bl: (r.bl - by).max(0.0),
    }
}

/// Approximate gaussian blur (CSS blur radius) with three box blurs on a
/// premultiplied RGBA pixmap.
pub fn blur(pm: &mut Pixmap, radius: f32) {
    let r = (radius / 2.0).round() as usize;
    if r == 0 {
        return;
    }
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let data = pm.data_mut();
    let mut tmp = vec![0u8; data.len()];
    for _ in 0..3 {
        box_pass(data, &mut tmp, w, h, r, true);
        box_pass(&tmp, data, w, h, r, false);
    }
}

fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| {
        if horizontal {
            (line * w + i) * 4
        } else {
            (i * w + line) * 4
        }
    };
    let div = (2 * r + 1) as u32;
    for line in 0..lines {
        let mut acc = [0u32; 4];
        // window [i - r, i + r], out-of-range pixels are transparent
        for i in 0..r.min(len) {
            let s = idx(line, i);
            for c in 0..4 {
                acc[c] += src[s + c] as u32;
            }
        }
        for i in 0..len {
            if i + r < len {
                let s = idx(line, i + r);
                for c in 0..4 {
                    acc[c] += src[s + c] as u32;
                }
            }
            let d = idx(line, i);
            for c in 0..4 {
                dst[d + c] = (acc[c] / div) as u8;
            }
            if i >= r {
                let s = idx(line, i - r);
                for c in 0..4 {
                    acc[c] -= src[s + c] as u32;
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ShadowKey {
    radius: [u32; 4],
    blur: u32,
    spread: u32,
    color: Color,
}

fn shadow_image(key: &ShadowKey, w: u32, h: u32, alpha_only: bool) -> Option<Pixmap> {
    shadow_raster(key, w, h, alpha_only, None)
}

fn shadow_raster(
    key: &ShadowKey,
    w: u32,
    h: u32,
    alpha_only: bool,
    limit: Option<u32>,
) -> Option<Pixmap> {
    let ext = key.blur + key.spread;
    let mut pm = Pixmap::new(
        limit.unwrap_or(w + 2 * ext).max(1),
        limit.unwrap_or(h + 2 * ext).max(1),
    )?;
    let grow = key.spread as f32;
    let [tl, tr, br, bl] = key.radius.map(f32::from_bits);
    let rr = Radius {
        tl: tl + grow,
        tr: tr + grow,
        br: br + grow,
        bl: bl + grow,
    };
    let sr = RectF::new(
        key.blur as f32,
        key.blur as f32,
        (w + 2 * key.spread) as f32,
        (h + 2 * key.spread) as f32,
    );
    if let Some(path) = rrect(sr, rr) {
        pm.fill_path(
            &path,
            &solid(key.color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if alpha_only {
        let (w, h) = (pm.width() as usize, pm.height() as usize);
        let mut alpha: Vec<u8> = pm.data().as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        let mut tmp = vec![0; alpha.len()];
        let r = (key.blur as f32 / 2.0).round() as usize;
        if r > 0 {
            for _ in 0..3 {
                alpha_pass(&alpha, &mut tmp, w, h, r);
                // Transposing each pass makes both passes contiguous.
                alpha_pass(&tmp, &mut alpha, h, w, r);
            }
        }
        for (px, a) in pm.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(alpha) {
            px[3] = a;
        }
    } else {
        blur(&mut pm, key.blur as f32);
    }
    Some(pm)
}

/// Equal radii share one blurred corner, including the full three-box
/// support beyond the slice boundary. Unequal radii keep all four corners.
fn shadow_tile(key: &ShadowKey, size: u32, cut: u32, support: u32) -> Option<Pixmap> {
    if !key.radius.iter().all(|r| *r == key.radius[0]) {
        return shadow_image(key, size, size, true);
    }
    let corner = shadow_raster(key, size, size, true, Some(cut + 1 + support))?;
    let side = 2 * cut + 1;
    let mut tile = Pixmap::new(side, side)?;
    let source = corner.data().as_chunks::<4>().0;
    let stride = corner.width() as usize;
    for (i, px) in tile
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (i % side as usize, i / side as usize);
        let sx = x.min(side as usize - 1 - x);
        let sy = y.min(side as usize - 1 - y);
        *px = source[sy * stride + sx];
    }
    Some(tile)
}

/// Horizontal box pass with transposed output; integer division matches blur().
fn alpha_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let div = (2 * r + 1) as u32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let mut acc: u32 = row[..r.min(w)].iter().map(|v| *v as u32).sum();
        for x in 0..w {
            if x + r < w {
                acc += row[x + r] as u32;
            }
            dst[x * h + y] = (acc / div) as u8;
            if x >= r {
                acc -= row[x - r] as u32;
            }
        }
    }
}

/// Small nine-slice sources by radii/blur/color, independent of window size.
/// Expanded shadows retain a byte-bounded LRU too: alternating panel/button
/// sizes must not reconstruct and allocate the same rasters every frame.
#[derive(Default)]
pub struct ShadowCache {
    map: HashMap<ShadowKey, (Option<Pixmap>, u64)>,
    expanded: Vec<(ShadowKey, u32, u32, Pixmap, u64)>,
    clock: u64,
}

impl ShadowCache {
    fn get(&mut self, w: f32, h: f32, rad: Radius, s: &Shadow) -> Option<&Pixmap> {
        self.clock += 1;
        let (w, h) = (w.round() as u32, h.round() as u32);
        let key = ShadowKey {
            radius: [
                rad.tl.to_bits(),
                rad.tr.to_bits(),
                rad.br.to_bits(),
                rad.bl.to_bits(),
            ],
            blur: s.blur.max(0.0).round() as u32,
            spread: s.spread.round().max(0.0) as u32,
            color: s.color,
        };
        if let Some(i) = self
            .expanded
            .iter()
            .position(|(k, ew, eh, _, _)| *k == key && *ew == w && *eh == h)
        {
            self.expanded[i].4 = self.clock;
            if let Some(entry) = self.map.get_mut(&key) {
                entry.1 = self.clock;
            }
            return Some(&self.expanded[i].3);
        }
        let support = 3 * (key.blur as f32 / 2.0).round() as u32;
        let radius = [rad.tl, rad.tr, rad.br, rad.bl]
            .into_iter()
            .fold(0.0, f32::max)
            .ceil() as u32;
        let cut = key.blur + key.spread + radius + key.spread + support + 2;
        let ext = key.blur + key.spread;
        let size = 2 * cut + 1 - 2 * ext;
        // Small boxes have interacting corners. Colored shadows retain the exact
        // RGBA rounding: reconstructing their RGB from alpha can lose >1 level.
        let tiled =
            w >= size && h >= size && key.color.r == 0 && key.color.g == 0 && key.color.b == 0;
        let pm = if tiled {
            let entry = self
                .map
                .entry(key.clone())
                .or_insert_with(|| (shadow_tile(&key, size, cut, support), self.clock));
            entry.1 = self.clock;
            let tile = entry.0.as_ref()?;
            let (pw, ph) = (w + 2 * ext, h + 2 * ext);
            let mut pm = Pixmap::new(pw, ph)?;
            let src = tile.data().as_chunks::<4>().0;
            let tw = tile.width() as usize;
            let index = |v: u32, len: u32| -> usize {
                if v < cut {
                    v as usize
                } else if v >= len - cut {
                    (2 * cut + 1 - (len - v)) as usize
                } else {
                    cut as usize
                }
            };
            for y in 0..ph {
                let sy = index(y, ph);
                let row = &mut pm.data_mut()
                    [y as usize * pw as usize * 4..(y as usize + 1) * pw as usize * 4];
                for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    *px = src[sy * tw + index(x as u32, pw)];
                }
            }
            pm
        } else {
            shadow_image(
                &key,
                w,
                h,
                key.color.r == 0 && key.color.g == 0 && key.color.b == 0,
            )?
        };
        self.expanded.push((key, w, h, pm, self.clock));
        self.expanded.last().map(|e| &e.3)
    }

    pub fn trim(&mut self) -> bool {
        const BUDGET: usize = 8 * 1024 * 1024;
        let mut bytes = self
            .expanded
            .iter()
            .map(|e| e.3.data().len())
            .sum::<usize>()
            + self
                .map
                .values()
                .filter_map(|e| e.0.as_ref())
                .map(|p| p.data().len())
                .sum::<usize>();
        let mut evicted = false;
        while bytes > BUDGET || self.expanded.len() > 32 {
            let expanded = self
                .expanded
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.4)
                .map(|(i, e)| (i, e.4));
            let tile = self
                .map
                .iter()
                .min_by_key(|(_, e)| e.1)
                .map(|(k, e)| (k.clone(), e.1));
            match (expanded, tile) {
                (Some((i, a)), Some((_, b))) if a <= b => {
                    bytes -= self.expanded.swap_remove(i).3.data().len()
                }
                (_, Some((k, _))) => {
                    bytes -= self
                        .map
                        .remove(&k)
                        .and_then(|e| e.0)
                        .map_or(0, |p| p.data().len())
                }
                (Some((i, _)), None) => bytes -= self.expanded.swap_remove(i).3.data().len(),
                (None, None) => break,
            }
            evicted = true;
        }
        evicted
    }

    pub fn end_frame(&mut self) -> bool {
        self.trim()
    }
}

/// Identity SourceOver with integer placement, avoiding pattern gather stages.
#[cfg(test)]
fn blit_integer(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32) {
    blit_integer_clipped(dst, src, x, y, None);
}

fn blit_integer_clipped(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32, clip: Option<RectF>) {
    let clip = clip.unwrap_or(RectF::new(
        0.0,
        0.0,
        dst.width() as f32,
        dst.height() as f32,
    ));
    let x0 = x.max(0).max(clip.x as i32) as usize;
    let y0 = y.max(0).max(clip.y as i32) as usize;
    let x1 = (x as i64 + src.width() as i64)
        .clamp(0, dst.width() as i64)
        .min(clip.right() as i64) as usize;
    let y1 = (y as i64 + src.height() as i64)
        .clamp(0, dst.height() as i64)
        .min(clip.bottom() as i64) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let dw = dst.width() as usize;
    let sw = src.width() as usize;
    for dy in y0..y1 {
        let sy = (dy as i64 - y as i64) as usize;
        let sx = (x0 as i64 - x as i64) as usize;
        let source = &src.data()[(sy * sw + sx) * 4..(sy * sw + sx + x1 - x0) * 4];
        let target = &mut dst.data_mut()[(dy * dw + x0) * 4..(dy * dw + x1) * 4];
        for (s, d) in source
            .as_chunks::<4>()
            .0
            .iter()
            .zip(target.as_chunks_mut::<4>().0)
        {
            match s[3] {
                0 => {}
                255 => *d = *s,
                a => {
                    for c in 0..4 {
                        d[c] = (s[c] as u32 + (d[c] as u32 * (255 - a as u32) + 127) / 255) as u8;
                    }
                }
            }
        }
    }
}

/// Paint target: a pixmap whose (0,0) is at window coordinates `origin`.
struct Target<'p> {
    pm: &'p mut Pixmap,
    ox: f32,
    oy: f32,
    mask: Option<&'p Mask>,
    clip: Option<RectF>,
}

impl Target<'_> {
    fn mask_for(&self, r: RectF) -> Option<&Mask> {
        if self.clip.is_none_or(|c| {
            c.contains(r.x, r.y) && c.right() >= r.right() && c.bottom() >= r.bottom()
        }) {
            None
        } else {
            self.mask
        }
    }
    fn tf(&self) -> Transform {
        Transform::from_translate(-self.ox, -self.oy)
    }
    fn fill(&mut self, path: &Path, c: Color, rule: FillRule) {
        if c.a == 0 {
            return;
        }
        let tf = self.tf();
        let b = path.bounds();
        let contained = self.clip.is_none_or(|r| {
            r.contains(b.x() - self.ox, b.y() - self.oy)
                && r.right() >= b.right() - self.ox
                && r.bottom() >= b.bottom() - self.oy
        });
        self.pm.fill_path(
            path,
            &solid(c),
            rule,
            tf,
            if contained { None } else { self.mask },
        );
    }
    fn draw(&mut self, src: &Pixmap, x: f32, y: f32, opacity: f32) {
        if opacity == 1.0 {
            blit_integer_clipped(
                self.pm,
                src,
                (x - self.ox).round() as i32,
                (y - self.oy).round() as i32,
                self.clip,
            );
            return;
        }
        let paint = PixmapPaint {
            opacity,
            blend_mode: BlendMode::SourceOver,
            quality: FilterQuality::Nearest,
        };
        self.pm.draw_pixmap(
            (x - self.ox).round() as i32,
            (y - self.oy).round() as i32,
            src.as_ref(),
            &paint,
            Transform::identity(),
            self.mask,
        );
    }
    /// Draw `src` placed at (x, y), clipped to `clip` (rounded by `rad`).
    fn blit_clipped(&mut self, src: &Pixmap, x: f32, y: f32, clip: RectF, rad: Radius) {
        let (x, y) = (x.round(), y.round());
        let bounds = RectF::new(x, y, src.width() as f32, src.height() as f32);
        if clip.intersect(&bounds).is_none() {
            return;
        }
        // Input viewports are rectangular on integer device coordinates. A
        // bounded blit avoids cloning the text raster and allocating a mask.
        if rad == Radius::default()
            && [clip.x, clip.y, clip.w, clip.h]
                .iter()
                .all(|v| v.fract() == 0.0)
        {
            let local = RectF::new(clip.x - self.ox, clip.y - self.oy, clip.w, clip.h);
            let clip = match self.clip {
                Some(c) => c.intersect(&local),
                None => Some(local),
            };
            if let Some(clip) = clip {
                blit_integer_clipped(
                    self.pm,
                    src,
                    (x - self.ox) as i32,
                    (y - self.oy) as i32,
                    Some(clip),
                );
            }
            return;
        }
        let Some(path) = rrect(clip, rad) else { return };
        if rad == Radius::default()
            && clip.contains(x, y)
            && clip.right() >= bounds.right()
            && clip.bottom() >= bounds.bottom()
        {
            self.draw(src, x, y, 1.0);
            return;
        }
        let Some(mut mask) = Mask::new(src.width(), src.height()) else {
            return;
        };
        mask.fill_path(
            &path,
            FillRule::Winding,
            true,
            Transform::from_translate(-x, -y),
        );
        let mut clipped = src.clone();
        clipped.apply_mask(&mask);
        self.draw(&clipped, x, y, 1.0);
    }
}

pub struct Painter<'a> {
    pub cx: &'a mut Ctx,
    pub vs: &'a ViewState,
    path: ElPath,
    damage_clip: Option<RectF>,
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        self.cx.paint_path = std::mem::take(&mut self.path);
    }
}

/// Cached immutable vector geometry for warmed paint paths (no per-frame
/// PathBuilder allocation for panel backgrounds, shadows or inset borders).
#[derive(Default)]
pub struct PathCache {
    paths: HashMap<([u32; 16], bool), (Option<Path>, u64)>,
    clock: u64,
}
impl PathCache {
    fn key(r: RectF, rad: Radius) -> [u32; 8] {
        [
            r.x.to_bits(),
            r.y.to_bits(),
            r.w.to_bits(),
            r.h.to_bits(),
            rad.tl.to_bits(),
            rad.tr.to_bits(),
            rad.br.to_bits(),
            rad.bl.to_bits(),
        ]
    }
    fn get(&mut self, a: RectF, ar: Radius, b: Option<(RectF, Radius)>) -> Option<&Path> {
        let mut key = [0; 16];
        key[..8].copy_from_slice(&Self::key(a, ar));
        if let Some((r, rad)) = b {
            key[8..].copy_from_slice(&Self::key(r, rad));
        }
        self.clock += 1;
        let entry = self.paths.entry((key, b.is_some())).or_insert_with(|| {
            let p = if let Some((r, rad)) = b {
                let mut pb = PathBuilder::new();
                push_rrect(&mut pb, a, ar);
                push_rrect(&mut pb, r, rad);
                pb.finish()
            } else {
                rrect(a, ar)
            };
            (p, self.clock)
        });
        entry.1 = self.clock;
        entry.0.as_ref()
    }
    pub fn trim(&mut self) {
        while self.paths.len() > 512 {
            let key = *self.paths.iter().min_by_key(|(_, e)| e.1).unwrap().0;
            self.paths.remove(&key);
        }
    }
}

/// Union of everything the tree may paint (element boxes plus their outer
/// shadows). Pixels outside stay transparent.
pub fn paint_bounds<M>(el: &Element<M>, n: &LNode) -> Option<RectF> {
    if !el.visible || !n.visible {
        return None;
    }
    let mut acc: Option<RectF> = None;
    let mut add = |r: RectF| {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        acc = Some(match acc {
            None => r,
            Some(a) => {
                let x = a.x.min(r.x);
                let y = a.y.min(r.y);
                RectF::new(
                    x,
                    y,
                    a.right().max(r.right()) - x,
                    a.bottom().max(r.bottom()) - y,
                )
            }
        });
    };
    let e = shadow_extent(&el.style)
        .max(el.hover.as_deref().map_or(0.0, shadow_extent))
        .max(el.pressed.as_deref().map_or(0.0, shadow_extent))
        .max(n.paint_outset)
        .ceil()
        + 8.0; // + text overhang / text-shadow
    add(RectF::new(
        n.rect.x - e,
        n.rect.y - e,
        n.rect.w + 2.0 * e,
        n.rect.h + 2.0 * e,
    ));
    for (i, cn) in n.children.iter().enumerate() {
        if let Some(ce) = child_at(el, i) {
            if let Some(mut r) = paint_bounds(ce, cn) {
                if let Some(clip) = n.clip {
                    match r.intersect(&clip) {
                        Some(c) => r = c,
                        None => continue,
                    }
                }
                add(r);
            }
        }
    }
    acc
}

/// Conservative ink bounds, excluding transparent layout-only wrappers.
pub fn ink_bounds<M>(el: &Element<M>, n: &LNode) -> Option<RectF> {
    if !el.visible || !n.visible {
        return None;
    }
    let draws =
        |s: &Style| s.background.is_some() || s.border_color.is_some() || !s.shadows.is_empty();
    let container = matches!(
        el.kind,
        Kind::Box { .. }
            | Kind::CenterBox { .. }
            | Kind::Overlay { .. }
            | Kind::Scroll { .. }
            | Kind::Spacer
    );
    let mut bounds = if !container
        || draws(&el.style)
        || el.hover.as_deref().is_some_and(draws)
        || el.pressed.as_deref().is_some_and(draws)
    {
        let e = shadow_extent(&el.style)
            .max(el.hover.as_deref().map_or(0.0, shadow_extent))
            .max(el.pressed.as_deref().map_or(0.0, shadow_extent))
            .max(n.paint_outset)
            .ceil()
            + 8.0;
        Some(n.rect.inset(-e, -e, -e, -e))
    } else {
        None
    };
    for (i, cn) in n.children.iter().enumerate() {
        if let Some(ce) = child_at(el, i) {
            if let Some(mut r) = ink_bounds(ce, cn) {
                if let Some(clip) = n.clip {
                    let Some(c) = r.intersect(&clip) else {
                        continue;
                    };
                    r = c;
                }
                bounds = Some(match bounds {
                    None => r,
                    Some(a) => {
                        let x = a.x.min(r.x);
                        let y = a.y.min(r.y);
                        RectF::new(
                            x,
                            y,
                            a.right().max(r.right()) - x,
                            a.bottom().max(r.bottom()) - y,
                        )
                    }
                });
            }
        }
    }
    bounds
}

fn shadow_extent(s: &Style) -> f32 {
    s.shadows
        .iter()
        .filter(|s| !s.inset)
        .map(|s| s.blur.max(0.0) + s.spread.max(0.0) + s.x.abs().max(s.y.abs()))
        .fold(0.0, f32::max)
}

impl<'a> Painter<'a> {
    pub fn new(cx: &'a mut Ctx, vs: &'a ViewState) -> Self {
        let mut path = std::mem::take(&mut cx.paint_path);
        path.clear();
        Self {
            cx,
            vs,
            path,
            damage_clip: None,
        }
    }

    pub fn paint_root<M>(&mut self, el: &Element<M>, node: &LNode, pm: &mut Pixmap) {
        self.paint_region(el, node, pm, 0.0, 0.0);
    }

    /// Integer device-coordinate origin: rasterization stays on the same pixel grid.
    pub fn paint_region<M>(
        &mut self,
        el: &Element<M>,
        node: &LNode,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
    ) {
        self.path.clear();
        let mut t = Target {
            pm,
            ox,
            oy,
            mask: None,
            clip: None,
        };
        self.paint(el, node, &self.cx.inherit(), &mut t);
    }

    /// Clip writes without clipping/rebasing vector geometry at damage edges.
    /// Keeping the same raster target preserves tiny-skia's edge coverage.
    pub fn paint_damage<M>(
        &mut self,
        el: &Element<M>,
        node: &LNode,
        pm: &mut Pixmap,
        origin: (f32, f32),
        mask: &Mask,
        region: RectF,
    ) {
        self.path.clear();
        self.damage_clip = Some(region);
        let clip = RectF::new(region.x - origin.0, region.y - origin.1, region.w, region.h);
        let complete = clip.x == 0.0
            && clip.y == 0.0
            && clip.w == pm.width() as f32
            && clip.h == pm.height() as f32;
        let mut t = Target {
            pm,
            ox: origin.0,
            oy: origin.1,
            mask: if complete { None } else { Some(mask) },
            clip: if complete { None } else { Some(clip) },
        };
        self.paint(el, node, &self.cx.inherit(), &mut t);
    }

    fn paint<M>(&mut self, el: &Element<M>, n: &LNode, inh: &Inherit, t: &mut Target) {
        if !el.visible || !n.visible {
            return;
        }
        let bounds = RectF::new(t.ox, t.oy, t.pm.width() as f32, t.pm.height() as f32);
        let cull = match self.damage_clip {
            Some(r) => match r.intersect(&bounds) {
                Some(r) => r,
                None => return,
            },
            None => bounds,
        };
        if paint_bounds(el, n).is_none_or(|r| r.intersect(&cull).is_none()) {
            return;
        }
        let st = if el.hover.is_none() && el.pressed.is_none() {
            std::borrow::Cow::Borrowed(&el.style)
        } else {
            effective(
                el,
                self.vs.is_hovered(&self.path),
                self.vs.is_pressed(&self.path),
            )
        };
        if st.opacity <= 0.0 {
            return;
        }
        if st.opacity < 1.0 {
            // Offscreen layer covering the element and its shadows.
            let Some(want) = paint_bounds(el, n) else {
                return;
            };
            let bounds = RectF::new(t.ox, t.oy, t.pm.width() as f32, t.pm.height() as f32);
            let Some(area) = want.intersect(&bounds) else {
                return;
            };
            let (lx, ly) = (area.x.floor(), area.y.floor());
            let (w, h) = (area.w.ceil() as u32 + 1, area.h.ceil() as u32 + 1);
            let cached = self
                .cx
                .layers
                .iter()
                .position(|p| p.width() == w && p.height() == h)
                .map(|i| self.cx.layers.swap_remove(i));
            let Some(mut layer) = cached.or_else(|| Pixmap::new(w, h)) else {
                return;
            };
            layer.data_mut().fill(0);
            {
                let mut lt = Target {
                    pm: &mut layer,
                    ox: lx,
                    oy: ly,
                    mask: None,
                    clip: None,
                };
                self.paint_self(el, &st, n, inh, &mut lt);
            }
            t.draw(&layer, lx, ly, st.opacity);
            self.cx.recycle_layer(layer);
            return;
        }
        self.paint_self(el, &st, n, inh, t);
    }

    fn paint_self<M>(
        &mut self,
        el: &Element<M>,
        st: &Style,
        n: &LNode,
        inh: &Inherit,
        t: &mut Target,
    ) {
        let inh2 = inh.child(st);
        let r = n.rect;
        let rad = clamp_radius(st.radius, r.w, r.h);
        // outer shadows (CSS: first shadow on top)
        for s in st
            .shadows
            .iter()
            .rev()
            .filter(|s| !s.inset && s.color.a > 0)
        {
            self.outer_shadow(t, r, rad, s);
        }
        if let Some(bg) = st.background {
            if let Some(p) = self.cx.paths.get(r, rad, None) {
                t.fill(p, bg, FillRule::Winding);
            }
        }
        for s in st.shadows.iter().rev().filter(|s| s.inset && s.color.a > 0) {
            inset_shadow(self.cx, t, r, rad, s);
        }
        let bw = st.borders();
        if [bw.top, bw.right, bw.bottom, bw.left]
            .iter()
            .any(|w| *w > 0.0)
        {
            if let Some(bc) = st.border_color {
                let mut pb = PathBuilder::new();
                push_rrect(&mut pb, r, rad);
                let rx = Radius {
                    tl: (rad.tl - bw.left).max(0.0),
                    tr: (rad.tr - bw.right).max(0.0),
                    br: (rad.br - bw.right).max(0.0),
                    bl: (rad.bl - bw.left).max(0.0),
                };
                let ry = Radius {
                    tl: (rad.tl - bw.top).max(0.0),
                    tr: (rad.tr - bw.top).max(0.0),
                    br: (rad.br - bw.bottom).max(0.0),
                    bl: (rad.bl - bw.bottom).max(0.0),
                };
                if let Some(inner) = rrect_xy(r.inset(bw.top, bw.right, bw.bottom, bw.left), rx, ry)
                {
                    pb.push_path(&inner);
                }
                if let Some(p) = pb.finish() {
                    t.fill(&p, bc, FillRule::EvenOdd);
                }
            }
        }
        self.paint_kind(el, st, n, &inh2, t);
        // children
        match n.clip {
            Some(clip) => {
                let bounds = RectF::new(t.ox, t.oy, t.pm.width() as f32, t.pm.height() as f32);
                let Some(area) = clip.intersect(&bounds) else {
                    return;
                };
                let (lx, ly) = (area.x.floor(), area.y.floor());
                let (w, h) = (area.w.ceil() as u32, area.h.ceil() as u32);
                let cached = self
                    .cx
                    .layers
                    .iter()
                    .position(|p| p.width() == w && p.height() == h)
                    .map(|i| self.cx.layers.swap_remove(i));
                let Some(mut layer) = cached.or_else(|| Pixmap::new(w, h)) else {
                    return;
                };
                layer.data_mut().fill(0);
                {
                    let mut lt = Target {
                        pm: &mut layer,
                        ox: lx,
                        oy: ly,
                        mask: None,
                        clip: None,
                    };
                    self.paint_children(el, n, &inh2, &mut lt);
                }
                t.draw(&layer, lx, ly, 1.0);
                self.cx.recycle_layer(layer);
            }
            None => self.paint_children(el, n, &inh2, t),
        }
    }

    fn paint_children<M>(&mut self, el: &Element<M>, n: &LNode, inh: &Inherit, t: &mut Target) {
        for (i, cn) in n.children.iter().enumerate() {
            if let Some(ce) = child_at(el, i) {
                self.path.push(i as u32);
                self.paint(ce, cn, inh, t);
                self.path.pop();
            }
        }
    }

    fn outer_shadow(&mut self, t: &mut Target, r: RectF, rad: Radius, s: &Shadow) {
        let ext = s.blur.max(0.0).round() + s.spread.max(0.0).round();
        if s.blur <= 0.0 {
            let sr = RectF::new(
                r.x + s.x - s.spread,
                r.y + s.y - s.spread,
                r.w + 2.0 * s.spread,
                r.h + 2.0 * s.spread,
            );
            let grow = s.spread;
            let mut pb = PathBuilder::new();
            push_rrect(
                &mut pb,
                sr,
                Radius {
                    tl: rad.tl + grow,
                    tr: rad.tr + grow,
                    br: rad.br + grow,
                    bl: rad.bl + grow,
                },
            );
            push_rrect(&mut pb, r, rad);
            if let Some(p) = pb.finish() {
                t.fill(&p, s.color, FillRule::EvenOdd);
            }
            return;
        }
        let Some(img) = self.cx.shadows.get(r.w, r.h, rad, s) else {
            return;
        };
        // Draw the shadow outside the box only (CSS clips it under the box).
        let x = r.x + s.x - ext;
        let y = r.y + s.y - ext;
        let outer = RectF::new(x, y, img.width() as f32, img.height() as f32);
        if let Some(area) = self.cx.paths.get(outer, Radius::default(), Some((r, rad))) {
            let paint = pattern(img, x.round(), y.round());
            let tf = t.tf();
            t.pm.fill_path(area, &paint, FillRule::EvenOdd, tf, t.mask);
        }
    }

    fn text_spec<'t>(
        inh: &Inherit,
        text: &'t str,
        ellipsize: super::element::Ellipsize,
        wrap: bool,
    ) -> TextSpec<'t> {
        TextSpec {
            text,
            font: inh.font,
            size: inh.size,
            weight: inh.weight,
            wrap,
            ellipsize,
        }
    }

    /// Draw text centered in `area` (rotated by `angle`), with its shadow.
    fn draw_text(
        &mut self,
        t: &mut Target,
        spec: &TextSpec,
        area: RectF,
        angle: f32,
        inh: &Inherit,
    ) {
        let vertical = is_vertical(angle);
        let max_w = if vertical { area.h } else { area.w };
        let (tw, th) = self.cx.text.measure(spec, Some(max_w));
        let (bw, bh) = if vertical { (th, tw) } else { (tw, th) };
        let x = (area.x + (area.w - bw) / 2.0).round();
        let y = (area.y + (area.h - bh) / 2.0).round();
        let shadow = inh.shadow.map(|s| (s.color, s.blur, s.x, s.y));
        for (color, blur_r, dx, dy) in shadow
            .into_iter()
            .chain(std::iter::once((inh.color, 0.0, 0.0, 0.0)))
        {
            let Some(raster) = self.cx.text.pixmap(spec, Some(max_w), color, blur_r) else {
                return;
            };
            let pm = &raster.pixmap;
            if !vertical {
                t.draw(pm, x + dx + raster.x as f32, y + dy + raster.y as f32, 1.0);
            } else {
                // rotate around the block center
                let (cx, cy) = (x + bw / 2.0 + dx - t.ox, y + bh / 2.0 + dy - t.oy);
                let rot = Transform::from_translate(cx, cy)
                    .pre_rotate(angle)
                    .pre_translate(-tw / 2.0 + raster.x as f32, -th / 2.0 + raster.y as f32);
                let paint = PixmapPaint {
                    opacity: 1.0,
                    blend_mode: BlendMode::SourceOver,
                    quality: FilterQuality::Bilinear,
                };
                let contained = t
                    .mask_for(RectF::new(area.x - t.ox, area.y - t.oy, area.w, area.h))
                    .is_none();
                t.pm.draw_pixmap(
                    0,
                    0,
                    pm.as_ref(),
                    &paint,
                    rot,
                    if contained { None } else { t.mask },
                );
            }
        }
    }

    fn paint_kind<M>(
        &mut self,
        el: &Element<M>,
        st: &Style,
        n: &LNode,
        inh: &Inherit,
        t: &mut Target,
    ) {
        let c = n.content;
        match &el.kind {
            Kind::Text {
                text,
                ellipsize,
                wrap,
                angle,
                limit_chars,
            } => {
                let s = display_text(text, *limit_chars);
                let spec = Self::text_spec(inh, &s, *ellipsize, *wrap);
                self.draw_text(t, &spec, c, *angle, inh);
            }
            Kind::Image { path, cover } => {
                let (w, h) = (c.w.round() as u32, c.h.round() as u32);
                let pos = st.image_position.unwrap_or((0.5, 0.5));
                if let Some((img, x, y)) = self
                    .cx
                    .images
                    .clipped(path, w, h, *cover, pos, c, n.rect, st.radius)
                {
                    t.draw(img, x, y, 1.0);
                }
            }
            Kind::Icon { name, size } => {
                let s = size.round().max(1.0) as u32;
                let Some(path) = self
                    .cx
                    .images
                    .icon_path(name, s.min(u16::MAX as u32) as u16)
                else {
                    return;
                };
                if let Some((img, x, y)) =
                    self.cx
                        .images
                        .clipped(&path, s, s, false, (0.5, 0.5), c, n.rect, st.radius)
                {
                    t.draw(img, x, y, 1.0);
                }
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
                let v = value.clamp(0.0, 1.0);
                let th = *thickness;
                let kd = if knob.is_some() {
                    knob_size(th, self.cx.scale)
                } else {
                    0.0
                };
                let (track_r, fill_r, kc) = match dir {
                    Direction::Row => {
                        let y = c.y + (c.h - th) / 2.0;
                        let x0 = c.x + kd / 2.0;
                        let len = (c.w - kd).max(0.0);
                        (
                            RectF::new(c.x, y, c.w, th),
                            RectF::new(c.x, y, highlight_length(c.w, th, v), th),
                            (x0 + len * v, c.y + c.h / 2.0),
                        )
                    }
                    Direction::Column => {
                        let x = c.x + (c.w - th) / 2.0;
                        let y1 = c.bottom() - kd / 2.0;
                        let len = (c.h - kd).max(0.0);
                        let top = y1 - len * v;
                        (
                            RectF::new(x, c.y, th, c.h),
                            RectF::new(
                                x,
                                c.bottom() - highlight_length(c.h, th, v),
                                th,
                                highlight_length(c.h, th, v),
                            ),
                            (c.x + c.w / 2.0, top),
                        )
                    }
                };
                let rr = Radius::all(th / 2.0);
                if let Some(p) = rrect(track_r, rr) {
                    t.fill(&p, *track, FillRule::Winding);
                }
                if fill_r.w > 0.0 && fill_r.h > 0.0 {
                    if let Some(p) = rrect(fill_r, rr) {
                        t.fill(&p, *fill, FillRule::Winding);
                    }
                }
                if let Some(kc_col) = knob {
                    if let Some(p) = PathBuilder::from_circle(kc.0, kc.1, kd / 2.0) {
                        t.fill(&p, *kc_col, FillRule::Winding);
                    }
                }
            }
            Kind::Progress {
                value,
                dir,
                track,
                fill,
                thickness,
            } => {
                let v = value.clamp(0.0, 1.0);
                let th = *thickness;
                let (tr, fr) = match dir {
                    Direction::Row => {
                        let y = c.y + (c.h - th) / 2.0;
                        (
                            RectF::new(c.x, y, c.w, th),
                            RectF::new(c.x, y, highlight_length(c.w, th, v), th),
                        )
                    }
                    Direction::Column => {
                        let x = c.x + (c.w - th) / 2.0;
                        (
                            RectF::new(x, c.y, th, c.h),
                            RectF::new(
                                x,
                                c.bottom() - highlight_length(c.h, th, v),
                                th,
                                highlight_length(c.h, th, v),
                            ),
                        )
                    }
                };
                let rr = Radius::all(th / 2.0);
                if let Some(p) = rrect(tr, rr) {
                    t.fill(&p, *track, FillRule::Winding);
                }
                if let Some(p) = rrect(fr, clamp_radius(rr, fr.w, fr.h)) {
                    t.fill(&p, *fill, FillRule::Winding);
                }
            }
            Kind::Ring {
                value,
                thickness,
                track,
                fill,
                ..
            } => {
                let th = *thickness;
                let (cx, cy) = (c.x + c.w / 2.0, c.y + c.h / 2.0);
                let rr = (c.w.min(c.h) - th) / 2.0;
                if rr <= 0.0 {
                    return;
                }
                let tf = t.tf();
                let stroke = Stroke {
                    width: th,
                    line_cap: LineCap::Butt,
                    ..Default::default()
                };
                if track.a > 0 {
                    if let Some(p) = PathBuilder::from_circle(cx, cy, rr) {
                        let none = t
                            .mask_for(RectF::new(
                                c.x - t.ox - 1.0,
                                c.y - t.oy - 1.0,
                                c.w + 2.0,
                                c.h + 2.0,
                            ))
                            .is_none();
                        t.pm.stroke_path(
                            &p,
                            &solid(*track),
                            &stroke,
                            tf,
                            if none { None } else { t.mask },
                        );
                    }
                }
                let v = value.clamp(0.0, 1.0);
                if v > 0.0 && fill.a > 0 {
                    if let Some(p) = arc(cx, cy, rr, v * 360.0) {
                        let none = t
                            .mask_for(RectF::new(
                                c.x - t.ox - 1.0,
                                c.y - t.oy - 1.0,
                                c.w + 2.0,
                                c.h + 2.0,
                            ))
                            .is_none();
                        t.pm.stroke_path(
                            &p,
                            &solid(*fill),
                            &stroke,
                            tf,
                            if none { None } else { t.mask },
                        );
                    }
                }
            }
            Kind::Input {
                key,
                value,
                placeholder,
                ..
            } => {
                let focused = self.vs.has_focus(key);
                let (shown, color) = if value.is_empty() {
                    (
                        placeholder.as_str(),
                        crate::theme::readable_text(
                            inh.color.alpha(inh.color.a as f32 / 255.0 * 0.5),
                        ),
                    )
                } else {
                    (value.as_str(), inh.color)
                };
                let spec = Self::text_spec(inh, shown, super::element::Ellipsize::None, false);
                let lh = self.cx.text.line_height(&spec);
                let cursor_idx = self
                    .vs
                    .cursor
                    .get(key)
                    .copied()
                    .unwrap_or(usize::MAX)
                    .min(value.chars().count());
                let cur_x = if value.is_empty() {
                    0.0
                } else {
                    let vs = Self::text_spec(inh, value, super::element::Ellipsize::None, false);
                    self.cx.text.cursor_x(&vs, cursor_idx)
                };
                let scroll = (cur_x + self.cx.scale.px(2.0) - c.w).max(0.0);
                let y = (c.y + (c.h - lh) / 2.0).round();
                if let Some(pm) = self.cx.text.pixmap(&spec, None, color, 0.0) {
                    t.blit_clipped(
                        &pm.pixmap,
                        c.x - scroll + pm.x as f32,
                        y + pm.y as f32,
                        c,
                        Radius::default(),
                    );
                }
                if focused && self.vs.blink_on {
                    let x = (c.x + cur_x - scroll).round();
                    let cr = RectF::new(
                        x,
                        y + self.cx.scale.px(1.0),
                        self.cx.scale.px(1.5),
                        lh - self.cx.scale.px(2.0),
                    );
                    if let Some(p) = rrect(cr, Radius::default()) {
                        t.fill(&p, inh.color, FillRule::Winding);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Clockwise arc from 12 o'clock spanning `deg` degrees.
fn arc(cx: f32, cy: f32, r: f32, deg: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let steps = ((deg / 90.0).ceil() as usize).max(1);
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = deg.to_radians();
    let seg = sweep / steps as f32;
    let k = 4.0 / 3.0 * (seg / 4.0).tan();
    pb.move_to(cx + r * start.cos(), cy + r * start.sin());
    for i in 0..steps {
        let a0 = start + seg * i as f32;
        let a1 = a0 + seg;
        let (c0, s0) = (a0.cos(), a0.sin());
        let (c1, s1) = (a1.cos(), a1.sin());
        pb.cubic_to(
            cx + r * (c0 - k * s0),
            cy + r * (s0 + k * c0),
            cx + r * (c1 + k * s1),
            cy + r * (s1 - k * c1),
            cx + r * c1,
            cy + r * s1,
        );
    }
    pb.finish()
}

/// CSS inset box-shadow: the band between the box and the box shrunk by
/// `spread` and moved by (x, y), blurred, clipped to the box.
fn inset_shadow(cx: &mut Ctx, t: &mut Target, r: RectF, rad: Radius, s: &Shadow) {
    let inner = RectF::new(
        r.x + s.x + s.spread,
        r.y + s.y + s.spread,
        r.w - 2.0 * s.spread,
        r.h - 2.0 * s.spread,
    );
    let inner_rad = shrink_radius(rad, s.spread);
    if s.blur <= 0.0 && s.x == 0.0 && s.y == 0.0 {
        // The common case: Aylur's `inset 0 0 0 1px color` border.
        if let Some(p) = cx.paths.get(r, rad, Some((inner, inner_rad))) {
            t.fill(p, s.color, FillRule::EvenOdd);
        }
        return;
    }
    let (w, h) = (r.w.ceil() as u32, r.h.ceil() as u32);
    let Some(mut tmp) = Pixmap::new(w.max(1), h.max(1)) else {
        return;
    };
    tmp.fill(sk(s.color));
    let local = Transform::from_translate(-r.x, -r.y);
    if let Some(p) = rrect(inner, inner_rad) {
        let mut clear = solid(Color::rgba(0, 0, 0, 255));
        clear.blend_mode = BlendMode::Clear;
        tmp.fill_path(&p, &clear, FillRule::Winding, local, None);
    }
    blur(&mut tmp, s.blur);
    if let (Some(mut m), Some(clip)) = (Mask::new(tmp.width(), tmp.height()), rrect(r, rad)) {
        m.fill_path(&clip, FillRule::Winding, true, local);
        tmp.apply_mask(&m);
    }
    t.draw(&tmp, r.x, r.y, 1.0);
}

/// GTK highlight minimum size is the trough thickness, even at zero.
pub fn highlight_length(length: f32, thickness: f32, value: f32) -> f32 {
    let min = thickness.max(0.0).min(length.max(0.0));
    min + (length.max(0.0) - min) * value.clamp(0.0, 1.0)
}

#[cfg(test)]
mod perf_tests {
    use super::*;
    use std::{hint::black_box, time::Instant};
    fn spec(blur: f32, spread: f32, color: Color) -> Shadow {
        Shadow {
            x: 0.0,
            y: 0.0,
            blur,
            spread,
            color,
            inset: false,
        }
    }
    fn key(rad: Radius, s: &Shadow) -> ShadowKey {
        ShadowKey {
            radius: [
                rad.tl.to_bits(),
                rad.tr.to_bits(),
                rad.br.to_bits(),
                rad.bl.to_bits(),
            ],
            blur: s.blur.round() as u32,
            spread: s.spread.round() as u32,
            color: s.color,
        }
    }
    #[test]
    fn nine_slice_matches_full_blur() {
        let mut maximum = 0;
        for (w, h) in [(17, 11), (180, 151), (461, 731)] {
            for rad in [
                Radius::all(0.0),
                Radius::all(13.4),
                Radius {
                    tl: 4.0,
                    tr: 17.0,
                    br: 0.0,
                    bl: 8.0,
                },
            ] {
                for (blur, spread) in [(1.0, 0.0), (5.0, 0.0), (12.0, 3.0)] {
                    for color in [Color::rgba(0, 0, 0, 153), Color::rgba(27, 143, 218, 179)] {
                        let s = spec(blur, spread, color);
                        let old = shadow_image(&key(rad, &s), w, h, false).unwrap();
                        let mut cache = ShadowCache::default();
                        let new = cache.get(w as f32, h as f32, rad, &s).unwrap();
                        let diff = old
                            .data()
                            .iter()
                            .zip(new.data())
                            .map(|(a, b)| a.abs_diff(*b))
                            .max()
                            .unwrap();
                        maximum = maximum.max(diff);
                        assert!(
                            diff <= 1,
                            "{w}x{h} {rad:?} blur={blur} spread={spread}: diff={diff}"
                        );
                    }
                }
            }
        }
        println!("shadow full/nine-slice max channel diff={maximum}");
    }
    #[test]
    #[ignore = "microbenchmark: run in release with --ignored --nocapture"]
    fn bench_shadows() {
        let rad = Radius::all(20.0);
        let s = spec(16.0, 0.0, Color::rgba(0, 0, 0, 153));
        let key = key(rad, &s);
        let t = Instant::now();
        for i in 0..40 {
            black_box(shadow_image(&key, 640 + i, 900, false));
        }
        let old = t.elapsed();
        let mut cache = ShadowCache::default();
        let t = Instant::now();
        for i in 0..40 {
            black_box(cache.get((640 + i) as f32, 900.0, rad, &s));
        }
        let new = t.elapsed();
        println!(
            "shadow varying sizes: full={old:?}, nine-slice={new:?}, speedup={:.2}x",
            old.as_secs_f64() / new.as_secs_f64()
        );
        assert_eq!(cache.map.len(), 1);
    }
}

#[cfg(test)]
mod blit_tests {
    use super::*;
    use std::{hint::black_box, time::Instant};
    fn random_pixmap(w: u32, h: u32, seed: u32) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        let mut rng = seed;
        for px in p.data_mut().as_chunks_mut::<4>().0 {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            let a = rng as u8;
            *px = [
                ((rng >> 8) as u8).min(a),
                ((rng >> 16) as u8).min(a),
                ((rng >> 24) as u8).min(a),
                a,
            ];
        }
        p
    }
    #[test]
    fn integer_blit_matches_skia() {
        let src = random_pixmap(259, 67, 123456);
        for (x, y) in [(0, 0), (-71, -11), (17, 23), (290, 90), (-1000, 0)] {
            let mut a = random_pixmap(301, 99, 9876);
            let mut b = a.clone();
            a.draw_pixmap(
                x,
                y,
                src.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            blit_integer(&mut b, &src, x, y);
            assert_eq!(a.data(), b.data(), "offset {x},{y}");
        }
    }
    #[test]
    #[ignore = "microbenchmark: run in release with --ignored --nocapture"]
    fn bench_integer_blit() {
        let mut src = random_pixmap(700, 800, 1234);
        // Typical scroll layer: mostly transparent, with opaque row content.
        for (i, px) in src.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if i % 5 < 3 {
                *px = [0; 4];
            } else if i % 5 == 3 {
                *px = [71, 113, 201, 255];
            }
        }
        let mut dst = Pixmap::new(900, 1000).unwrap();
        let t = Instant::now();
        for _ in 0..100 {
            dst.draw_pixmap(
                17,
                23,
                black_box(src.as_ref()),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let old = t.elapsed();
        let t = Instant::now();
        for _ in 0..100 {
            blit_integer(black_box(&mut dst), black_box(&src), 17, 23);
        }
        let new = t.elapsed();
        println!(
            "integer blit: skia={old:?}, direct={new:?}, speedup={:.2}x",
            old.as_secs_f64() / new.as_secs_f64()
        );
    }
}
