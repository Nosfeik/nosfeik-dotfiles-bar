//! Box layout. Two passes over the element tree: `measure` (natural outer
//! size within the available space, used by parents to distribute space) and
//! `arrange` (final rectangles, producing an `LNode` tree that mirrors the
//! element tree and is used for painting and hit-testing).
//!
//! Size semantics (GTK3 CSS + eww):
//! - `margin` is outside the border box; `padding` and `border_width` inside.
//! - `min_width`/`min_height` are content-box minimums (like GTK CSS).
//! - `width`/`height` (eww `:width`/`:height`) and `max_*` are border-box sizes.
//! - Elements fill their allocation on an axis when their align is `Fill`,
//!   otherwise they take their natural size and are positioned by the align.

use std::borrow::Cow;

use super::element::{Align, Direction, Element, Kind, Style};
use super::images::ImageCache;
use super::state::{Path, ViewState};
use super::style::{effective, Inherit};
use super::text::{TextEngine, TextSpec};

pub const INF: f32 = f32::INFINITY;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn inset(&self, t: f32, r: f32, b: f32, l: f32) -> RectF {
        RectF {
            x: self.x + l,
            y: self.y + t,
            w: (self.w - l - r).max(0.0),
            h: (self.h - t - b).max(0.0),
        }
    }
    pub fn intersect(&self, o: &RectF) -> Option<RectF> {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        (r > x && b > y).then(|| RectF::new(x, y, r - x, b - y))
    }
}

/// Laid-out element. `children` mirrors the element's children by index
/// (CenterBox: start, center, end; Ring/Scroll: the child).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LNode {
    /// Border box in window coordinates (scroll offsets already applied).
    pub rect: RectF,
    /// Content box (border box minus border and padding).
    pub content: RectF,
    pub visible: bool,
    pub children: Vec<LNode>,
    /// Scroll viewport: descendants are clipped to it.
    pub clip: Option<RectF>,
    /// Largest scroll offset of a Scroll element.
    pub scroll_max: f32,
    /// Ink and inherited text shadow outside the logical border box.
    pub paint_outset: f32,
}

/// Engine resources shared by every window.
#[derive(Default)]
pub struct Ctx {
    pub scale: super::scale::Scale,
    pub text: TextEngine,
    pub images: ImageCache,
    pub shadows: super::paint::ShadowCache,
    pub layers: Vec<tiny_skia::Pixmap>,
    pub paint_path: Path,
    pub paths: super::paint::PathCache,
}

impl Ctx {
    pub fn inherit(&self) -> Inherit {
        Inherit {
            size: self.scale.px(14.0),
            ..Inherit::default()
        }
    }

    pub fn recycle_layer(&mut self, layer: tiny_skia::Pixmap) {
        const BUDGET: usize = 2 * 1024 * 1024;
        let size = layer.data().len();
        if size > BUDGET {
            return;
        }
        let mut bytes: usize = self.layers.iter().map(|p| p.data().len()).sum();
        while bytes + size > BUDGET {
            bytes -= self.layers.remove(0).data().len();
        }
        self.layers.push(layer);
    }

    /// Enforce byte budgets without discarding warm popup resources.
    pub fn trim(&mut self) {
        let evicted = self.images.trim() | self.shadows.trim();
        Self::release_heap(evicted);
    }

    fn release_heap(evicted: bool) {
        if evicted {
            #[cfg(target_env = "gnu")]
            // SAFETY: plain libc call, no pointers involved.
            unsafe {
                libc::malloc_trim(0);
            }
        }
    }

    pub fn end_frame(&mut self) {
        self.paths.trim();
        let evicted = self.text.end_frame() | self.images.end_frame() | self.shadows.end_frame();
        Self::release_heap(evicted);
    }
}

pub fn child_count<M>(el: &Element<M>) -> usize {
    match &el.kind {
        Kind::Box { children, .. } | Kind::Overlay { children } => children.len(),
        Kind::CenterBox { .. } => 3,
        Kind::Ring { child: Some(_), .. } | Kind::Scroll { .. } => 1,
        _ => 0,
    }
}

pub fn child_at<M>(el: &Element<M>, i: usize) -> Option<&Element<M>> {
    match &el.kind {
        Kind::Box { children, .. } | Kind::Overlay { children } => children.get(i),
        Kind::CenterBox {
            start, center, end, ..
        } => match i {
            0 => start.as_deref(),
            1 => center.as_deref(),
            2 => end.as_deref(),
            _ => None,
        },
        Kind::Ring { child, .. } => child.as_deref().filter(|_| i == 0),
        Kind::Scroll { child, .. } => (i == 0).then_some(&**child),
        _ => None,
    }
}

/// Element at `path` from `root`.
pub fn element_at<'a, M>(root: &'a Element<M>, path: &[u32]) -> Option<&'a Element<M>> {
    let mut el = root;
    for &i in path {
        el = child_at(el, i as usize)?;
    }
    Some(el)
}

pub fn node_at<'a>(root: &'a LNode, path: &[u32]) -> Option<&'a LNode> {
    let mut n = root;
    for &i in path {
        n = n.children.get(i as usize)?;
    }
    Some(n)
}

/// Text actually displayed after `limit_chars`.
pub fn display_text(text: &str, limit: Option<usize>) -> Cow<'_, str> {
    match limit {
        Some(n) if text.chars().count() > n => {
            let mut s: String = text.chars().take(n).collect();
            s.push('…');
            Cow::Owned(s)
        }
        _ => Cow::Borrowed(text),
    }
}

pub fn is_vertical(angle: f32) -> bool {
    let a = angle.rem_euclid(360.0);
    (a - 90.0).abs() < 1.0 || (a - 270.0).abs() < 1.0
}

fn main_cross(dir: Direction, w: f32, h: f32) -> (f32, f32) {
    match dir {
        Direction::Row => (w, h),
        Direction::Column => (h, w),
    }
}

fn from_main_cross(dir: Direction, m: f32, c: f32) -> (f32, f32) {
    main_cross(dir, m, c)
}

fn resolve(
    content_plus: f32,
    min: Option<f32>,
    fixed: Option<f32>,
    max: Option<f32>,
    extra: f32,
) -> f32 {
    if let Some(f) = fixed {
        return f.max(0.0);
    }
    let mut v = content_plus.max(min.map(|m| m + extra).unwrap_or(0.0));
    if let Some(m) = max {
        v = v.min(m);
    }
    v.max(0.0)
}

/// Knob diameter of a slider.
pub fn knob_size(thickness: f32, scale: super::scale::Scale) -> f32 {
    thickness + scale.px(8.0)
}

/// Place a child of natural outer size `nat` inside `alloc` per its aligns.
fn place(alloc: RectF, nat: (f32, f32), halign: Align, valign: Align) -> RectF {
    let ax = |a: Align, start: f32, len: f32, n: f32| -> (f32, f32) {
        let n = n.min(len);
        match a {
            Align::Fill => (start, len),
            Align::Start => (start, n),
            Align::Center => (start + (len - n) / 2.0, n),
            Align::End => (start + len - n, n),
        }
    };
    let (x, w) = ax(halign, alloc.x, alloc.w, nat.0);
    let (y, h) = ax(valign, alloc.y, alloc.h, nat.1);
    RectF::new(x, y, w, h)
}

pub struct Layouter<'a> {
    pub cx: &'a mut Ctx,
    pub vs: &'a ViewState,
    path: Path,
}

struct Line {
    /// (main, cross) outer sizes of each child; hidden children are (0, 0).
    sizes: Vec<(f32, f32)>,
    total: f32,
    cross: f32,
}

impl<'a> Layouter<'a> {
    pub fn new(cx: &'a mut Ctx, vs: &'a ViewState) -> Self {
        Self {
            cx,
            vs,
            path: Vec::new(),
        }
    }

    fn style<'e, M>(&self, el: &'e Element<M>) -> Cow<'e, Style> {
        if el.hover.is_none() && el.pressed.is_none() {
            return Cow::Borrowed(&el.style);
        }
        effective(
            el,
            self.vs.is_hovered(&self.path),
            self.vs.is_pressed(&self.path),
        )
    }

    /// Lay out `root` to fill `w`x`h`.
    pub fn layout<M>(&mut self, root: &Element<M>, w: f32, h: f32) -> LNode {
        self.path.clear();
        let inh = self.cx.inherit();
        let nat = self.measure(root, &inh, w, h);
        let r = place(RectF::new(0.0, 0.0, w, h), nat, root.halign, root.valign);
        self.arrange(root, &inh, r)
    }

    fn with_child<R>(&mut self, i: usize, f: impl FnOnce(&mut Self) -> R) -> R {
        self.path.push(i as u32);
        let r = f(self);
        self.path.pop();
        r
    }

    /// Natural outer size (margins included) within `maxw` x `maxh`.
    pub fn measure<M>(
        &mut self,
        el: &Element<M>,
        inh: &Inherit,
        maxw: f32,
        maxh: f32,
    ) -> (f32, f32) {
        if !el.visible {
            return (0.0, 0.0);
        }
        let st = super::style::layout_style(&self.style(el));
        let inh2 = inh.child(&st);
        let m = st.margin;
        let bw = st.borders();
        let ph = st.padding.left + st.padding.right + bw.left + bw.right;
        let pv = st.padding.top + st.padding.bottom + bw.top + bw.bottom;
        let bw_avail = st
            .width
            .unwrap_or_else(|| (maxw - m.left - m.right).min(st.max_width.unwrap_or(INF)));
        let bh_avail = st
            .height
            .unwrap_or_else(|| (maxh - m.top - m.bottom).min(st.max_height.unwrap_or(INF)));
        let (cw, ch) = self.content_size(
            el,
            &inh2,
            (bw_avail - ph).max(0.0),
            (bh_avail - pv).max(0.0),
        );
        let w = resolve(cw + ph, st.min_width, st.width, st.max_width, ph);
        let h = resolve(ch + pv, st.min_height, st.height, st.max_height, pv);
        (w + m.left + m.right, h + m.top + m.bottom)
    }

    #[allow(clippy::too_many_arguments)]
    fn line<'e, M: 'e>(
        &mut self,
        n: usize,
        get: impl Fn(usize) -> Option<&'e Element<M>>,
        dir: Direction,
        spacing: f32,
        homogeneous: bool,
        l: f32,
        c: f32,
        inh: &Inherit,
    ) -> Line {
        let mut sizes = vec![(0.0, 0.0); n];
        let mut vis = Vec::new();
        for (i, s) in sizes.iter_mut().enumerate() {
            let Some(ch) = get(i) else { continue };
            if !ch.visible {
                continue;
            }
            vis.push(i);
            let (mw, mh) = from_main_cross(dir, l, c);
            let (w, h) = self.with_child(i, |me| me.measure(ch, inh, mw, mh));
            *s = main_cross(dir, w, h);
        }
        let sp = spacing * vis.len().saturating_sub(1) as f32;
        let remeasure = |me: &mut Self, i: usize, main: f32| -> (f32, f32) {
            let ch = get(i).expect("visible child");
            let (mw, mh) = from_main_cross(dir, main, c);
            let (w, h) = me.with_child(i, |me| me.measure(ch, inh, mw, mh));
            main_cross(dir, w, h)
        };
        if homogeneous && !vis.is_empty() {
            let mut each = vis.iter().map(|&i| sizes[i].0).fold(0.0, f32::max);
            if l.is_finite() && each * vis.len() as f32 + sp > l {
                each = ((l - sp) / vis.len() as f32).max(0.0);
                for &i in &vis {
                    sizes[i] = remeasure(self, i, each);
                }
            }
            for &i in &vis {
                sizes[i].0 = sizes[i].0.max(each);
            }
        } else {
            let total: f32 = vis.iter().map(|&i| sizes[i].0).sum::<f32>() + sp;
            if l.is_finite() && total > l + 0.01 {
                let mut deficit = total - l;
                let mut order = vis.clone();
                order.sort_by(|&a, &b| sizes[b].0.total_cmp(&sizes[a].0));
                for i in order {
                    if deficit <= 0.01 {
                        break;
                    }
                    let old = sizes[i].0;
                    let target = (old - deficit).max(0.0);
                    let new = remeasure(self, i, target);
                    if new.0 < old {
                        deficit -= old - new.0;
                        sizes[i] = new;
                    }
                }
            }
        }
        let total = vis.iter().map(|&i| sizes[i].0).sum::<f32>() + sp;
        let cross = vis.iter().map(|&i| sizes[i].1).fold(0.0, f32::max);
        Line {
            sizes,
            total,
            cross,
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

    fn content_size<M>(&mut self, el: &Element<M>, inh: &Inherit, cw: f32, ch: f32) -> (f32, f32) {
        match &el.kind {
            Kind::Box {
                dir,
                spacing,
                homogeneous,
                children,
            } => {
                let (l, c) = main_cross(*dir, cw, ch);
                let line = self.line(
                    children.len(),
                    |i| children.get(i),
                    *dir,
                    *spacing,
                    *homogeneous,
                    l,
                    c,
                    inh,
                );
                from_main_cross(*dir, line.total, line.cross)
            }
            Kind::CenterBox { dir, .. } => {
                let (l, c) = main_cross(*dir, cw, ch);
                let mut s = [(0.0, 0.0); 3];
                for (i, slot) in s.iter_mut().enumerate() {
                    if let Some(chd) = child_at(el, i) {
                        let (mw, mh) = from_main_cross(*dir, l, c);
                        let (w, h) = self.with_child(i, |me| me.measure(chd, inh, mw, mh));
                        *slot = main_cross(*dir, w, h);
                    }
                }
                let min = s[0].0 + s[1].0 + s[2].0;
                let nat = if s[1].0 > 0.0 {
                    s[0].0.max(s[2].0) * 2.0 + s[1].0
                } else {
                    min
                };
                let main = nat.min(l).max(min);
                let cross = s.iter().map(|v| v.1).fold(0.0, f32::max);
                from_main_cross(*dir, main, cross)
            }
            Kind::Overlay { children } => {
                let mut r: (f32, f32) = (0.0, 0.0);
                for (i, c) in children.iter().enumerate() {
                    let (w, h) = self.with_child(i, |me| me.measure(c, inh, cw, ch));
                    r = (r.0.max(w), r.1.max(h));
                }
                r
            }
            Kind::Text {
                text,
                ellipsize,
                wrap,
                angle,
                limit_chars,
            } => {
                let t = display_text(text, *limit_chars);
                let spec = Self::text_spec(inh, &t, *ellipsize, *wrap);
                if is_vertical(*angle) {
                    let (w, h) = self.cx.text.measure(&spec, Some(ch));
                    (h, w)
                } else {
                    self.cx.text.measure(&spec, Some(cw))
                }
            }
            Kind::Image { path, .. } => match self.cx.images.dimensions(path) {
                Some((iw, ih)) => {
                    let (iw, ih) = (self.cx.scale.px(iw as f32), self.cx.scale.px(ih as f32));
                    let s = (cw / iw).min(ch / ih).min(1.0);
                    (iw * s, ih * s)
                }
                None => (0.0, 0.0),
            },
            Kind::Icon { size, .. } => (*size, *size),
            Kind::Slider {
                dir,
                thickness,
                knob,
                ..
            } => {
                let cross = if knob.is_some() {
                    knob_size(*thickness, self.cx.scale)
                } else {
                    *thickness
                };
                from_main_cross(*dir, self.cx.scale.px(32.0), cross)
            }
            Kind::Progress { dir, thickness, .. } => from_main_cross(*dir, 0.0, *thickness),
            Kind::Ring {
                thickness, child, ..
            } => {
                let inner = match child {
                    Some(c) => self.with_child(0, |me| me.measure(c, inh, cw, ch)),
                    None => (0.0, 0.0),
                };
                let d = inner.0.max(inner.1) + 2.0 * thickness;
                (d, d)
            }
            Kind::Input {
                value, placeholder, ..
            } => {
                let shown = if value.is_empty() { placeholder } else { value };
                let spec = Self::text_spec(inh, shown, super::element::Ellipsize::None, false);
                let (w, h) = self.cx.text.measure(&spec, None);
                ((w + self.cx.scale.px(2.0)).min(cw), h)
            }
            Kind::Scroll { child, .. } => {
                let (w, h) = self.with_child(0, |me| me.measure(child, inh, cw, INF));
                (w, if ch.is_finite() { h.min(ch) } else { h })
            }
            Kind::Spacer => (0.0, 0.0),
        }
    }

    /// Final layout of `el` in its allocation `outer` (margins included).
    pub fn arrange<M>(&mut self, el: &Element<M>, inh: &Inherit, outer: RectF) -> LNode {
        if !el.visible {
            return LNode {
                rect: RectF::new(outer.x, outer.y, 0.0, 0.0),
                ..Default::default()
            };
        }
        let st = super::style::layout_style(&self.style(el));
        let inh2 = inh.child(&st);
        let m = st.margin;
        let mut b = outer.inset(m.top, m.right, m.bottom, m.left);
        // max_* caps even a Fill allocation
        b.w = b.w.min(st.max_width.unwrap_or(INF));
        b.h = b.h.min(st.max_height.unwrap_or(INF));
        // Snap to whole pixels for crisp edges.
        let (x0, y0) = (b.x.round(), b.y.round());
        let rect = RectF::new(
            x0,
            y0,
            (b.right().round() - x0).max(0.0),
            (b.bottom().round() - y0).max(0.0),
        );
        let bw = st.borders();
        let p = st.padding;
        let content = rect.inset(
            p.top + bw.top,
            p.right + bw.right,
            p.bottom + bw.bottom,
            p.left + bw.left,
        );
        let mut node = LNode {
            rect,
            content,
            visible: true,
            children: Vec::new(),
            clip: None,
            scroll_max: 0.0,
            paint_outset: 0.0,
        };
        if let Kind::Text {
            text,
            ellipsize,
            wrap,
            angle,
            limit_chars,
        } = &el.kind
        {
            let shown = display_text(text, *limit_chars);
            let spec = Self::text_spec(&inh2, &shown, *ellipsize, *wrap);
            let max_w = if is_vertical(*angle) {
                content.h
            } else {
                content.w
            };
            node.paint_outset = self.cx.text.overhang(&spec, Some(max_w));
            if let Some(s) = inh2.shadow {
                node.paint_outset += s.blur.max(0.0).round() * 2.0 + s.x.abs().max(s.y.abs());
            }
        }
        match &el.kind {
            Kind::Box {
                dir,
                spacing,
                homogeneous,
                children,
            } => {
                let dir = *dir;
                let (l, c) = main_cross(dir, content.w, content.h);
                let line = self.line(
                    children.len(),
                    |i| children.get(i),
                    dir,
                    *spacing,
                    *homogeneous,
                    l,
                    c,
                    &inh2,
                );
                let vis: Vec<usize> = (0..children.len())
                    .filter(|&i| children[i].visible)
                    .collect();
                let mut mains: Vec<f32> = line.sizes.iter().map(|s| s.0).collect();
                let sp_total = spacing * vis.len().saturating_sub(1) as f32;
                if *homogeneous && !vis.is_empty() {
                    let each = ((l - sp_total) / vis.len() as f32).max(0.0);
                    for &i in &vis {
                        mains[i] = each;
                    }
                } else {
                    let extra = l - line.total;
                    let exp: Vec<usize> = vis
                        .iter()
                        .copied()
                        .filter(|&i| children[i].expand)
                        .collect();
                    if extra > 0.0 && !exp.is_empty() {
                        for &i in &exp {
                            mains[i] += extra / exp.len() as f32;
                        }
                    }
                }
                let (start_main, start_cross) = main_cross(dir, content.x, content.y);
                let mut pos = start_main;
                for (i, ch) in children.iter().enumerate() {
                    if !ch.visible {
                        let (x, y) = from_main_cross(dir, pos, start_cross);
                        node.children.push(LNode {
                            rect: RectF::new(x, y, 0.0, 0.0),
                            ..Default::default()
                        });
                        continue;
                    }
                    let (ax, ay) = from_main_cross(dir, pos, start_cross);
                    let (aw, ah) = from_main_cross(dir, mains[i], c);
                    let alloc = RectF::new(ax, ay, aw, ah);
                    let nat = from_main_cross(dir, line.sizes[i].0, line.sizes[i].1);
                    let r = place(alloc, nat, ch.halign, ch.valign);
                    let n = self.with_child(i, |me| me.arrange(ch, &inh2, r));
                    node.children.push(n);
                    pos += mains[i] + spacing;
                }
            }
            Kind::CenterBox { dir, .. } => {
                let dir = *dir;
                let (l, c) = main_cross(dir, content.w, content.h);
                let (sm, sc) = main_cross(dir, content.x, content.y);
                let mut nat = [(0.0f32, 0.0f32); 3];
                for (i, slot) in nat.iter_mut().enumerate() {
                    if let Some(ch) = child_at(el, i) {
                        let (mw, mh) = from_main_cross(dir, l, c);
                        let (w, h) = self.with_child(i, |me| me.measure(ch, &inh2, mw, mh));
                        *slot = main_cross(dir, w, h);
                    }
                }
                let s = nat[0].0.min(l);
                let e = nat[2].0.min((l - s).max(0.0));
                let mut cm = nat[1].0.min((l - s - e).max(0.0));
                let mut cx = (l - cm) / 2.0;
                if cx < s {
                    cx = s;
                }
                if cx + cm > l - e {
                    cx = (l - e - cm).max(s);
                    cm = cm.min(l - e - cx);
                }
                let slots = [(0.0, s), (cx, cm), (l - e, e)];
                for (i, (off, len)) in slots.into_iter().enumerate() {
                    match child_at(el, i) {
                        Some(ch) => {
                            let (ax, ay) = from_main_cross(dir, sm + off, sc);
                            let (aw, ah) = from_main_cross(dir, len, c);
                            let n = from_main_cross(dir, nat[i].0.min(len), nat[i].1);
                            let r = place(RectF::new(ax, ay, aw, ah), n, ch.halign, ch.valign);
                            let n = self.with_child(i, |me| me.arrange(ch, &inh2, r));
                            node.children.push(n);
                        }
                        None => node.children.push(LNode::default()),
                    }
                }
            }
            Kind::Overlay { children } => {
                for (i, ch) in children.iter().enumerate() {
                    let n = self.with_child(i, |me| {
                        let nat = me.measure(ch, &inh2, content.w, content.h);
                        let r = place(content, nat, ch.halign, ch.valign);
                        me.arrange(ch, &inh2, r)
                    });
                    node.children.push(n);
                }
            }
            Kind::Ring {
                child: Some(ch),
                thickness,
                ..
            } => {
                let t = *thickness;
                let inner = content.inset(t, t, t, t);
                let n = self.with_child(0, |me| {
                    let nat = me.measure(ch, &inh2, inner.w, inner.h);
                    let r = place(inner, nat, ch.halign, ch.valign);
                    me.arrange(ch, &inh2, r)
                });
                node.children.push(n);
            }
            Kind::Scroll { key, child } => {
                let n = self.with_child(0, |me| {
                    let (_, h) = me.measure(child, &inh2, content.w, INF);
                    let max = (h - content.h).max(0.0);
                    let off = me.vs.scroll_offset(key).clamp(0.0, max);
                    node.scroll_max = max;
                    let alloc = RectF::new(
                        content.x,
                        content.y - off.round(),
                        content.w,
                        h.max(content.h),
                    );
                    let nat = me.measure(child, &inh2, content.w, alloc.h);
                    let r = place(alloc, nat, child.halign, Align::Fill);
                    me.arrange(child, &inh2, r)
                });
                node.clip = Some(content);
                node.children.push(n);
            }
            _ => {}
        }
        node
    }
}

/// Deepest element under (x, y), as a path. None if outside the root.
pub fn hit_test(root: &LNode, x: f32, y: f32) -> Option<Path> {
    fn rec(n: &LNode, x: f32, y: f32, path: &mut Path) -> bool {
        if !n.visible || !n.rect.contains(x, y) {
            return false;
        }
        if let Some(c) = n.clip {
            if !c.contains(x, y) {
                return true;
            }
        }
        for (i, c) in n.children.iter().enumerate().rev() {
            path.push(i as u32);
            if rec(c, x, y, path) {
                return true;
            }
            path.pop();
        }
        true
    }
    let mut p = Vec::new();
    rec(root, x, y, &mut p).then_some(p)
}

/// Rectangles of the visible content of a window: elements that paint
/// something or react to input, without descending into them. Used for the
/// click-through input shape and close-on-outside.
pub fn content_rects<M>(el: &Element<M>, n: &LNode, out: &mut Vec<RectF>) {
    if !el.visible || !n.visible || n.rect.w <= 0.0 || n.rect.h <= 0.0 {
        return;
    }
    let paints = el.style.background.is_some_and(|c| c.a > 0)
        || el.style.shadows.iter().any(|s| !s.inset && s.color.a > 0)
        || el.on_click.is_some()
        || el.on_right_click.is_some()
        || el.on_middle_click.is_some()
        || el.on_scroll.is_some()
        || !matches!(
            el.kind,
            Kind::Box { .. } | Kind::CenterBox { .. } | Kind::Overlay { .. } | Kind::Spacer
        );
    if paints {
        out.push(n.rect);
        return;
    }
    for (i, c) in n.children.iter().enumerate() {
        if let Some(ce) = child_at(el, i) {
            content_rects(ce, c, out);
        }
    }
}
