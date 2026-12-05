//! Retained per-element paint fingerprints. Parent changes invalidate descendants
//! (inherited styles, opacity and scroll clips); sibling changes stay independent.
use super::{
    element::Element,
    hash::local_hash,
    layout::{child_at, LNode, RectF},
    paint::paint_bounds,
    state::ViewState,
};

#[derive(Clone, Copy)]
struct Stamp {
    hash: u64,
    rect: RectF,
    content: RectF,
    clip: Option<RectF>,
    visible: bool,
    outset: f32,
    bounds: Option<RectF>,
    end: usize,
    paints_box: bool,
}

#[derive(Default)]
pub struct Damage {
    old: Vec<Stamp>,
    next: Vec<Stamp>,
    path: Vec<u32>,
    pub rects: Vec<RectF>,
}

fn union(a: RectF, b: RectF) -> RectF {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    RectF::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

impl Damage {
    fn collect<M>(&mut self, el: &Element<M>, n: &LNode, vs: &ViewState) {
        let i = self.next.len();
        self.next.push(Stamp {
            hash: local_hash(el, vs, &self.path),
            rect: n.rect,
            content: n.content,
            clip: n.clip,
            visible: n.visible,
            outset: n.paint_outset,
            bounds: paint_bounds(el, n),
            end: 0,
            paints_box: !matches!(
                el.kind,
                super::element::Kind::Box { .. }
                    | super::element::Kind::Overlay { .. }
                    | super::element::Kind::CenterBox { .. }
                    | super::element::Kind::Scroll { .. }
                    | super::element::Kind::Spacer
            ) || [
                &el.style,
                el.hover.as_deref().unwrap_or(&el.style),
                el.pressed.as_deref().unwrap_or(&el.style),
            ]
            .iter()
            .any(|s| s.background.is_some() || s.border_color.is_some() || !s.shadows.is_empty()),
        });
        for (j, child) in n.children.iter().enumerate() {
            if let Some(el) = child_at(el, j) {
                self.path.push(j as u32);
                self.collect(el, child, vs);
                self.path.pop();
            }
        }
        self.next[i].end = self.next.len();
    }

    fn add_bounds(&mut self, bounds: Option<RectF>, viewport: RectF) {
        if let Some(r) = bounds.and_then(|r| r.intersect(&viewport)) {
            self.rects.push(RectF::new(
                r.x.floor(),
                r.y.floor(),
                r.right().ceil() - r.x.floor(),
                r.bottom().ceil() - r.y.floor(),
            ));
        }
    }

    fn diff(&mut self, old: Option<usize>, next: Option<usize>, viewport: RectF) {
        match (old, next) {
            (Some(i), Some(j)) => {
                let (a, b) = (self.old[i], self.next[j]);
                if a.hash != b.hash
                    || a.clip != b.clip
                    || a.visible != b.visible
                    || a.outset != b.outset
                    || ((a.paints_box || b.paints_box)
                        && (a.rect != b.rect || a.content != b.content))
                {
                    self.add_bounds(a.bounds, viewport);
                    self.add_bounds(b.bounds, viewport);
                    return;
                }
                let (mut ai, mut bi) = (i + 1, j + 1);
                while ai < a.end || bi < b.end {
                    let ap = (ai < a.end).then_some(ai);
                    let bp = (bi < b.end).then_some(bi);
                    self.diff(ap, bp, viewport);
                    if let Some(k) = ap {
                        ai = self.old[k].end;
                    }
                    if let Some(k) = bp {
                        bi = self.next[k].end;
                    }
                }
            }
            (Some(i), None) => self.add_bounds(self.old[i].bounds, viewport),
            (None, Some(j)) => self.add_bounds(self.next[j].bounds, viewport),
            (None, None) => {}
        }
    }

    pub fn update<M>(
        &mut self,
        el: &Element<M>,
        n: &LNode,
        vs: &ViewState,
        viewport: RectF,
        force: bool,
    ) {
        self.rects.clear();
        self.next.clear();
        self.collect(el, n, vs);
        if force || self.old.is_empty() {
            self.rects.push(viewport);
        } else {
            // Walk corresponding child positions independently. A row gaining a
            // description or a filter removing rows must not shift every stamp
            // after it, nor invalidate unrelated ancestors and siblings.
            self.diff(Some(0), Some(0), viewport);
            // Merge overlaps and nearby small rectangles, avoiding repeated paints.
            let mut i = 0;
            while i < self.rects.len() {
                let mut j = i + 1;
                while j < self.rects.len() {
                    let a = self.rects[i];
                    let b = self.rects[j];
                    let u = union(a, b);
                    if a.inset(-2.0, -2.0, -2.0, -2.0).intersect(&b).is_some()
                        || u.w * u.h <= a.w * a.h + b.w * b.h + 256.0
                    {
                        self.rects[i] = u;
                        self.rects.swap_remove(j);
                        // The enlarged rect may overlap an earlier candidate.
                        j = i + 1;
                    } else {
                        j += 1;
                    }
                }
                i += 1;
            }
            // Every paint traverses ancestors (including panel backgrounds and
            // clipped layers). Bound that cost when many list leaves change,
            // while keeping the fallback inside the changed content's bounds.
            if self.rects.len() > 4 {
                let bbox = self.rects.iter().copied().reduce(union).unwrap();
                self.rects.clear();
                self.rects.push(bbox);
            }
        }
        std::mem::swap(&mut self.old, &mut self.next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bus::TOPICS,
        ui::{
            self,
            layout::{Ctx, Layouter},
            paint::{ink_bounds, Painter},
            scale::Scale,
            state::ViewState,
        },
        views::{self, BarPos, State},
    };
    use std::collections::{HashMap, HashSet};
    use tiny_skia::Pixmap;

    fn fixture(pos: BarPos) -> State {
        let mut topics = HashMap::new();
        for &name in TOPICS {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("reference/topics/{name}.json"));
            if let Ok(s) = std::fs::read_to_string(p) {
                topics.insert(name, serde_json::from_str(&s).unwrap());
            }
        }
        let cover = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../eww/assets/wallpapers/1.jpeg");
        let player = serde_json::json!({"busName":"org.mpris.MediaPlayer2.spotify","name":"spotify","icon":"\u{f1bc}",
            "title":"Fixture track","artist":"Fixture artist","cover":cover,"status":"Playing",
            "canNext":true,"canPrev":true,"canPlay":true,"shuffle":false,"loop":"None","volume":65.0,"length":245.0,"lengthStr":"4:05"});
        topics.insert(
            "media",
            serde_json::json!({"preferred":player,"players":[player]}),
        );
        topics.insert("media_positions",serde_json::json!({"spotify":{"position":98.0,"positionStr":"1:38","length":245.0,"lengthStr":"4:05"}}));
        State {
            pos,
            screen: ui::Screen {
                width: 1600,
                height: 1000,
            },
            topics,
            open: HashSet::new(),
            launcher_query: String::new(),
            clipboard_query: String::new(),
            ui: HashMap::new(),
        }
    }
    fn tree(name: &str, st: &State) -> Element<views::Msg> {
        match name {
            "systray" => views::tray::popup(st, st.screen),
            "tray_menu" => views::tray::menu(st, st.screen),
            "rog" => views::rog::panel(st, st.screen),
            "calendar" => views::popups::calendar(st),
            "media" => views::popups::media(st),
            "quicksettings" => views::popups::quicksettings(st),
            "powermenu" => views::popups::powermenu(st),
            "app_launcher" => views::tools::app_launcher(st),
            "clipboard" => views::tools::clipboard(st),
            "wallpapers" => views::tools::wallpapers(st),
            "display" => views::tools::display(st),
            "keyboard" => views::tools::keyboard(st),
            "bar" => {
                if st.pos == BarPos::Left {
                    views::bar::vertical(st)
                } else {
                    views::bar::horizontal(st)
                }
            }
            "osd" => views::osd::volume(st),
            _ => unreachable!(),
        }
    }
    fn copy_region(dst: &mut Pixmap, src: &Pixmap, x: usize, y: usize) {
        let stride = dst.width() as usize * 4;
        let row = src.width() as usize * 4;
        for j in 0..src.height() as usize {
            let offset = (j + y) * stride + x * 4;
            dst.data_mut()[offset..offset + row]
                .copy_from_slice(&src.data()[j * row..(j + 1) * row]);
        }
    }
    #[test]
    fn every_popup_damage_and_crop_match_full_render_at_both_scales() {
        for scale in [1.0, 1.6] {
            let mut cx = Ctx {
                scale: Scale::new(scale),
                ..Default::default()
            };
            for pos in [BarPos::Left, BarPos::Top] {
                for name in views::POPUPS.iter().copied().chain(["bar", "osd"]) {
                    let mut st = fixture(pos);
                    let (lw, lh) = if name == "bar" {
                        if pos == BarPos::Left {
                            (53, 1000)
                        } else {
                            (1600, 35)
                        }
                    } else {
                        (1600, 1000)
                    };
                    let (w, h) = (cx.scale.px(lw as f32) as u32, cx.scale.px(lh as f32) as u32);
                    let viewport = RectF::new(0.0, 0.0, w as f32, h as f32);
                    let mut vs = ViewState {
                        blink_on: true,
                        ..Default::default()
                    };
                    let mut damage = Damage::default();
                    let mut retained = Pixmap::new(w, h).unwrap();
                    let mut crop_damage = Damage::default();
                    let mut crop_retained: Option<Pixmap> = None;
                    let mut previous_crop = None;
                    for step in 0..if name == "app_launcher" { 10 } else { 4 } {
                        if step == 1 {
                            vs.blink_on = false;
                        }
                        if step == 2 {
                            st.launcher_query = "a".into();
                            st.clipboard_query = "a".into();
                            if let Some(sys) = st.topics.get_mut("sys") {
                                sys["clock"]["minutes"] = "59".into();
                                sys["cpu"] = 42.into();
                            }
                        }
                        if step >= 4 && name == "app_launcher" {
                            let apps = st.topics.get_mut("apps").unwrap().as_array_mut().unwrap();
                            match step {
                                4 => {
                                    apps.remove(1);
                                }
                                5 => {
                                    apps.truncate(2);
                                }
                                6 => {
                                    apps[0]["description"] = "".into();
                                }
                                7 => {
                                    apps.swap(0, 1);
                                }
                                8 => {
                                    apps.clear();
                                }
                                _ => {}
                            }
                        }
                        let mut el = tree(name, &st);
                        cx.scale.element(&mut el);
                        if let Some(key) = super::super::x11::first_autofocus(&el) {
                            vs.focus = Some(key);
                        }
                        let n = Layouter::new(&mut cx, &vs).layout(&el, w as f32, h as f32);
                        if step == 3 {
                            vs.hover =
                                ui::layout::hit_test(&n, cx.scale.px(140.0), cx.scale.px(100.0));
                        }
                        let n = Layouter::new(&mut cx, &vs).layout(&el, w as f32, h as f32);
                        let mut full = Pixmap::new(w, h).unwrap();
                        Painter::new(&mut cx, &vs).paint_root(&el, &n, &mut full);
                        damage.update(&el, &n, &vs, viewport, step == 0);
                        for r in &damage.rects {
                            let mut mask = tiny_skia::Mask::new(w, h).unwrap();
                            for y in r.y as usize..r.bottom() as usize {
                                let stride = w as usize;
                                retained.data_mut()[(y * stride + r.x as usize) * 4
                                    ..(y * stride + r.right() as usize) * 4]
                                    .fill(0);
                                mask.data_mut()
                                    [y * stride + r.x as usize..y * stride + r.right() as usize]
                                    .fill(255);
                            }
                            Painter::new(&mut cx, &vs).paint_damage(
                                &el,
                                &n,
                                &mut retained,
                                (0.0, 0.0),
                                &mask,
                                *r,
                            );
                        }
                        assert!(
                            retained.data() == full.data(),
                            "damage: {name} {pos:?} {scale} step {step}; diff={}",
                            retained
                                .data()
                                .iter()
                                .zip(full.data())
                                .filter(|(a, b)| a != b)
                                .count()
                        );
                        if let Some(r) = ink_bounds(&el, &n).and_then(|r| r.intersect(&viewport)) {
                            let (x, y) = (r.x.floor(), r.y.floor());
                            let mut cropped = Pixmap::new(
                                (r.right().ceil() - x) as u32,
                                (r.bottom().ceil() - y) as u32,
                            )
                            .unwrap();
                            Painter::new(&mut cx, &vs).paint_region(&el, &n, &mut cropped, x, y);
                            let crop_rect =
                                RectF::new(x, y, cropped.width() as f32, cropped.height() as f32);
                            let force = previous_crop != Some(crop_rect);
                            if force {
                                crop_retained =
                                    Some(Pixmap::new(cropped.width(), cropped.height()).unwrap());
                            }
                            let cr = crop_retained.as_mut().unwrap();
                            crop_damage.update(&el, &n, &vs, crop_rect, force);
                            for r in &crop_damage.rects {
                                let mut mask =
                                    tiny_skia::Mask::new(cr.width(), cr.height()).unwrap();
                                let stride = cr.width() as usize;
                                let x0 = (r.x - x) as usize;
                                let x1 = (r.right() - x) as usize;
                                for y in (r.y - y) as usize..(r.bottom() - y) as usize {
                                    cr.data_mut()[(y * stride + x0) * 4..(y * stride + x1) * 4]
                                        .fill(0);
                                    mask.data_mut()[y * stride + x0..y * stride + x1].fill(255);
                                }
                                Painter::new(&mut cx, &vs).paint_damage(
                                    &el,
                                    &n,
                                    cr,
                                    (x, y),
                                    &mask,
                                    *r,
                                );
                            }
                            assert!(
                                cr.data() == cropped.data(),
                                "cropped damage: {name} {pos:?} {scale} step {step}"
                            );
                            previous_crop = Some(crop_rect);
                            let mut restored = Pixmap::new(w, h).unwrap();
                            copy_region(&mut restored, &cropped, x as usize, y as usize);
                            assert!(
                                restored.data() == full.data(),
                                "crop: {name} {pos:?} {scale} step {step}; diff={}",
                                restored
                                    .data()
                                    .iter()
                                    .zip(full.data())
                                    .filter(|(a, b)| a != b)
                                    .count()
                            );
                        }
                        cx.end_frame();
                    }
                }
            }
        }
    }

    #[test]
    fn removing_one_row_keeps_unchanged_sibling_pixels_out_of_damage() {
        let mut cx = Ctx::default();
        let vs = ViewState::default();
        let mut damage = Damage::default();
        let viewport = RectF::new(0.0, 0.0, 1000.0, 1000.0);
        for count in [3, 2] {
            let el = ui::column::<()>(
                (0..count)
                    .map(|i| {
                        ui::text(format!("row {i}")).with(|s| {
                            s.height = Some(100.0);
                        })
                    })
                    .collect(),
            )
            .halign(ui::Align::Start)
            .valign(ui::Align::Start);
            let node = Layouter::new(&mut cx, &vs).layout(&el, 1000.0, 1000.0);
            damage.update(&el, &node, &vs, viewport, false);
        }
        assert!(!damage.rects.is_empty());
        assert!(damage.rects.iter().all(|r| r.y >= 192.0));
    }

    #[test]
    fn leaf_changes_stay_local_and_removal_clears_old_pixels() {
        let mut cx = Ctx::default();
        let vs = ViewState::default();
        let mut d = Damage::default();
        let viewport = RectF::new(0.0, 0.0, 1000.0, 1000.0);
        for s in ["12:00", "12:01"] {
            let el = ui::column::<()>(vec![ui::text(s), ui::text("unchanged")])
                .halign(ui::Align::Start)
                .valign(ui::Align::Start);
            let n = Layouter::new(&mut cx, &vs).layout(&el, 1000.0, 1000.0);
            d.update(&el, &n, &vs, viewport, false);
        }
        assert_eq!(d.rects.len(), 1);
        assert!(d.rects[0].w * d.rects[0].h < 10_000.0);
        let empty = ui::spacer::<()>();
        let n = Layouter::new(&mut cx, &vs).layout(&empty, 1000.0, 1000.0);
        d.update(&empty, &n, &vs, viewport, false);
        assert_eq!(d.rects, vec![viewport]);
    }
}
