//! Layout tests: sizes and positions of nested boxes, centerbox,
//! homogeneous, expand, hidden children, margins/padding, scroll, hit-test.

use super::element::*;
use super::layout::{hit_test, Ctx, LNode, Layouter, RectF};
use super::state::ViewState;

type E = Element<()>;

fn lay(el: &E, w: f32, h: f32) -> LNode {
    let mut cx = Ctx::default();
    let vs = ViewState::default();
    Layouter::new(&mut cx, &vs).layout(el, w, h)
}

/// Fixed-size leaf.
fn block(w: f32, h: f32) -> E {
    Element::new(Kind::Spacer).with(|s| {
        s.width = Some(w);
        s.height = Some(h);
    })
}

fn r(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF::new(x, y, w, h)
}

#[test]
fn row_packs_children_at_start() {
    let el = row(vec![block(10.0, 5.0), block(20.0, 8.0)]).spacing(4.0);
    let n = lay(&el, 100.0, 30.0);
    assert_eq!(n.rect, r(0.0, 0.0, 100.0, 30.0));
    // valign Fill (default) stretches on the cross axis, like GTK: a fixed
    // size is a request, not a cap.
    assert_eq!(n.children[0].rect, r(0.0, 0.0, 10.0, 30.0));
    assert_eq!(n.children[1].rect, r(14.0, 0.0, 20.0, 30.0));
    let el = row(vec![block(10.0, 5.0).valign(Align::Start), block(20.0, 8.0).valign(Align::End)]);
    let n = lay(&el, 100.0, 30.0);
    assert_eq!(n.children[0].rect, r(0.0, 0.0, 10.0, 5.0));
    assert_eq!(n.children[1].rect, r(10.0, 22.0, 20.0, 8.0));
}

#[test]
fn column_cross_fill_and_align() {
    let el = column(vec![
        row(vec![]).with(|s| s.height = Some(10.0)),
        block(20.0, 10.0).halign(Align::Center),
        block(20.0, 10.0).halign(Align::End),
    ]);
    let n = lay(&el, 100.0, 50.0);
    assert_eq!(n.children[0].rect, r(0.0, 0.0, 100.0, 10.0));
    assert_eq!(n.children[1].rect, r(40.0, 10.0, 20.0, 10.0));
    assert_eq!(n.children[2].rect, r(80.0, 20.0, 20.0, 10.0));
}

#[test]
fn nested_padding_margin_border() {
    let inner = block(10.0, 10.0).with(|s| s.margin = Edges::all(2.0));
    let el = row(vec![inner])
        .with(|s| {
            s.padding = Edges::trbl(1.0, 2.0, 3.0, 4.0);
            s.border_width = 1.0;
        })
        .halign(Align::Start)
        .valign(Align::Start);
    let n = lay(&el, 200.0, 200.0);
    // content 14x14 (block + margins) + padding (6 x 4) + border 2
    assert_eq!(n.rect, r(0.0, 0.0, 14.0 + 6.0 + 2.0, 14.0 + 4.0 + 2.0));
    assert_eq!(n.content, r(5.0, 2.0, 14.0, 14.0));
    assert_eq!(n.children[0].rect, r(7.0, 4.0, 10.0, 10.0));
}

#[test]
fn min_size_is_content_box_width_is_border_box() {
    let a = row::<()>(vec![]).with(|s| {
        s.min_width = Some(20.0);
        s.padding = Edges::all(5.0);
    });
    let b = row::<()>(vec![]).with(|s| {
        s.width = Some(20.0);
        s.padding = Edges::all(5.0);
    });
    let el = row(vec![a, b]);
    let n = lay(&el, 200.0, 40.0);
    assert_eq!(n.children[0].rect.w, 30.0);
    assert_eq!(n.children[1].rect.w, 20.0);
    assert_eq!(n.children[1].content.w, 10.0);
}

#[test]
fn expand_shares_free_space() {
    let el = row(vec![block(10.0, 10.0), row(vec![]).expand(true), row(vec![]).expand(true), block(10.0, 10.0)]);
    let n = lay(&el, 100.0, 10.0);
    assert_eq!(n.children[1].rect, r(10.0, 0.0, 40.0, 10.0));
    assert_eq!(n.children[2].rect, r(50.0, 0.0, 40.0, 10.0));
    assert_eq!(n.children[3].rect, r(90.0, 0.0, 10.0, 10.0));
}

#[test]
fn spacer_pushes_to_end() {
    let el = row(vec![block(10.0, 10.0), spacer(), block(10.0, 10.0)]);
    let n = lay(&el, 100.0, 10.0);
    assert_eq!(n.children[2].rect.x, 90.0);
}

#[test]
fn homogeneous_equal_slots() {
    let el = flex(
        Direction::Row,
        10.0,
        true,
        vec![row(vec![]), row(vec![]), block(5.0, 5.0).halign(Align::Center).valign(Align::Center)],
    );
    let n = lay(&el, 110.0, 20.0);
    assert_eq!(n.children[0].rect, r(0.0, 0.0, 30.0, 20.0));
    assert_eq!(n.children[1].rect, r(40.0, 0.0, 30.0, 20.0));
    // natural 5x5 centered in the third 30x20 slot
    // (92.5, 7.5) snapped to whole pixels
    assert_eq!(n.children[2].rect, r(93.0, 8.0, 5.0, 5.0));
}

#[test]
fn homogeneous_natural_size_is_widest_child() {
    let el = flex(Direction::Row, 0.0, true, vec![block(10.0, 4.0), block(30.0, 4.0)]).halign(Align::Start);
    let n = lay(&el, 200.0, 4.0);
    assert_eq!(n.rect.w, 60.0);
    assert_eq!(n.children[1].rect.x, 30.0);
}

#[test]
fn hidden_children_take_no_space() {
    let el = row(vec![block(10.0, 10.0), block(50.0, 10.0).visible(false), block(10.0, 10.0)]).spacing(5.0);
    let n = lay(&el, 100.0, 10.0);
    assert!(!n.children[1].visible);
    assert_eq!(n.children[2].rect.x, 15.0);
    let el = row(vec![block(10.0, 10.0), block(50.0, 10.0).visible(false)]).halign(Align::Start);
    assert_eq!(lay(&el, 100.0, 10.0).rect.w, 10.0);
}

#[test]
fn centerbox_keeps_center_centered() {
    let el = center_box(Direction::Row, Some(block(30.0, 10.0)), Some(block(20.0, 10.0)), Some(block(10.0, 10.0)));
    let n = lay(&el, 200.0, 10.0);
    assert_eq!(n.children[0].rect, r(0.0, 0.0, 30.0, 10.0));
    assert_eq!(n.children[1].rect, r(90.0, 0.0, 20.0, 10.0));
    assert_eq!(n.children[2].rect, r(190.0, 0.0, 10.0, 10.0));
}

#[test]
fn centerbox_vertical_and_overlap() {
    let el = center_box(Direction::Column, Some(block(10.0, 50.0)), Some(block(10.0, 20.0)), None);
    let n = lay(&el, 10.0, 100.0);
    // centered would start at 40 < 50: pushed after the start child
    assert_eq!(n.children[1].rect.y, 50.0);
    assert!(!n.children[2].visible);
}

#[test]
fn overlay_stacks_with_alignment() {
    let el = overlay(vec![block(100.0, 50.0), block(10.0, 10.0).halign(Align::End).valign(Align::End)]);
    let n = lay(&el, 100.0, 50.0);
    assert_eq!(n.children[1].rect, r(90.0, 40.0, 10.0, 10.0));
}

#[test]
fn root_alignment_and_max_size() {
    let el = row(vec![]).with(|s| {
        s.max_width = Some(50.0);
    });
    let n = lay(&el, 100.0, 20.0);
    assert_eq!(n.rect.w, 50.0);
    let el = block(10.0, 10.0).halign(Align::Center).valign(Align::End);
    assert_eq!(lay(&el, 100.0, 20.0).rect, r(45.0, 10.0, 10.0, 10.0));
}

#[test]
fn scroll_clips_and_offsets() {
    let content = column(vec![block(10.0, 40.0), block(10.0, 40.0), block(10.0, 40.0)]);
    let el = scroll("s", content).with(|s| s.height = Some(50.0)).valign(Align::Start);
    let mut cx = Ctx::default();
    let mut vs = ViewState::default();
    let n = Layouter::new(&mut cx, &vs).layout(&el, 100.0, 100.0);
    assert_eq!(n.rect.h, 50.0);
    assert_eq!(n.scroll_max, 70.0);
    assert_eq!(n.clip, Some(r(0.0, 0.0, 100.0, 50.0)));
    vs.scroll.insert("s".into(), 500.0);
    let n = Layouter::new(&mut cx, &vs).layout(&el, 100.0, 100.0);
    assert_eq!(n.children[0].children[2].rect.y, 80.0 - 70.0);
    // below the viewport nothing is hit
    assert_eq!(hit_test(&n, 5.0, 60.0), None);
    assert_eq!(hit_test(&n, 5.0, 20.0), Some(vec![0, 2]));
}

#[test]
fn hit_test_prefers_top_overlay_child() {
    let el = overlay(vec![block(100.0, 100.0), row(vec![block(10.0, 10.0)]).halign(Align::Start).valign(Align::Start)]);
    let n = lay(&el, 100.0, 100.0);
    assert_eq!(hit_test(&n, 5.0, 5.0), Some(vec![1, 0]));
    assert_eq!(hit_test(&n, 50.0, 50.0), Some(vec![0]));
    assert_eq!(hit_test(&n, 150.0, 50.0), None);
}

#[test]
fn text_has_size_and_ellipsizes() {
    let t: E = text("Hello world");
    let mut cx = Ctx::default();
    let vs = ViewState::default();
    let inh = super::style::Inherit::default();
    let (w, h) = Layouter::new(&mut cx, &vs).measure(&t, &inh, f32::INFINITY, f32::INFINITY);
    assert!(w > 40.0 && w < 120.0, "w = {w}");
    assert_eq!(
        h,
        cx.text.line_height(&super::text::TextSpec {
            text: "",
            font: Font::Sans,
            size: 14.0,
            weight: FontWeight::Normal,
            wrap: false,
            ellipsize: Ellipsize::None
        })
    );
    let el: E = row(vec![text_with("A very long piece of text that will not fit", Ellipsize::End, false, None)]);
    let n = Layouter::new(&mut cx, &vs).layout(&el, 80.0, 20.0);
    assert!(n.children[0].rect.w <= 80.0, "ellipsized to {}", n.children[0].rect.w);
    let rot: E = rotated_text("Hello world", 90.0);
    let (rw, rh) = Layouter::new(&mut cx, &vs).measure(&rot, &inh, f32::INFINITY, f32::INFINITY);
    assert_eq!((rw, rh), (h, w));
}

#[test]
fn shrinks_ellipsizable_child_in_row() {
    let el = row(vec![block(50.0, 10.0), text_with("Some long title text here", Ellipsize::End, false, None)]);
    let n = lay(&el, 100.0, 20.0);
    let t = &n.children[1].rect;
    assert!(t.x >= 50.0 && t.right() <= 100.5, "{t:?}");
}

#[test]
fn hover_style_changes_layout_only_when_hovered() {
    let el = row(vec![block(10.0, 10.0)
        .hover(Style { padding: Edges::all(5.0), ..Style::new() })
        .halign(Align::Start)
        .valign(Align::Start)]);
    let mut cx = Ctx::default();
    let mut vs = ViewState::default();
    let n = Layouter::new(&mut cx, &vs).layout(&el, 100.0, 100.0);
    assert_eq!(n.children[0].content, r(0.0, 0.0, 10.0, 10.0));
    vs.hover = Some(vec![0]);
    let n = Layouter::new(&mut cx, &vs).layout(&el, 100.0, 100.0);
    // fixed width is border-box: padding eats into it
    assert_eq!(n.children[0].content, r(5.0, 5.0, 0.0, 0.0));
}

#[test]
fn css_sizes_round_before_measure_and_arrange() {
    let el: E = row(vec![])
        .with(|s| {
            s.min_width = Some(5.6);
            s.min_height = Some(0.2);
            s.padding = Edges::trbl(0.2, 5.6, 2.9, 1.0);
            s.margin = Edges::trbl(0.4, 2.8, 3.9, 4.2);
        })
        .halign(Align::Start)
        .valign(Align::Start);
    let n = lay(&el, 100.0, 100.0);
    assert_eq!(n.rect, r(4.0, 1.0, 11.0, 4.0));
    assert_eq!(n.content, r(5.0, 2.0, 5.0, 1.0));
    let rounded = el.with(|s| {
        s.min_width = Some(5.0);
        s.min_height = Some(1.0);
        s.padding = Edges::trbl(1.0, 5.0, 2.0, 1.0);
        s.margin = Edges::trbl(1.0, 2.0, 3.0, 4.0);
    });
    assert_eq!(n, lay(&rounded, 100.0, 100.0));
}

#[test]
fn per_side_borders_affect_layout_style_and_paint() {
    let el: E = row(vec![])
        .with(|s| {
            s.min_width = Some(20.0);
            s.min_height = Some(10.0);
            s.border_width = 8.0; // overridden by explicit sides, including zeros
            s.border_sides = Some(Edges::trbl(0.0, 0.0, 2.0, 0.0));
            s.border_color = Some(Color::hex(0xffffff));
        })
        .halign(Align::Start)
        .valign(Align::Start);
    let n = lay(&el, 40.0, 30.0);
    assert_eq!(n.rect, r(0.0, 0.0, 20.0, 12.0));
    assert_eq!(n.content, r(0.0, 0.0, 20.0, 10.0));
    let pm = super::render_pixmap(&el, 40, 30, None).unwrap();
    assert_eq!(pm.pixel(10, 0).unwrap().alpha(), 0);
    assert_eq!(pm.pixel(10, 10).unwrap().alpha(), 255);
    let merged = super::style::merge(&el.style, &Style { border_sides: Some(Edges::ZERO), ..Style::new() });
    assert_eq!(merged.borders(), Edges::ZERO);
}

#[test]
fn slider_and_progress_highlights_include_minimum_in_both_directions() {
    for dir in [Direction::Row, Direction::Column] {
        for value in [0.0, 0.4, 1.0] {
            let track = Color::hex(0x222222);
            let fill = Color::hex(0xff0000);
            for el in [progress::<()>(value, dir, track, fill, 10.0), slider(value, dir, track, fill, 10.0, |_| ())] {
                let (w, h) = if dir == Direction::Row { (100, 10) } else { (10, 100) };
                let pm = super::render_pixmap(&el, w, h, None).unwrap();
                let count = (0..100)
                    .filter(|&p| {
                        let px = if dir == Direction::Row { pm.pixel(p, 5) } else { pm.pixel(5, 99 - p) }.unwrap();
                        px.red() > 200
                    })
                    .count();
                let expected = (10.0 + 90.0 * value) as usize;
                assert_eq!(count, expected, "{dir:?}, value {value}");
            }
        }
    }
}

#[test]
fn image_and_icon_clip_at_element_corners_inside_scroll() {
    let path = std::env::temp_dir().join(format!("aylur-clip-{}.png", std::process::id()));
    let mut image = tiny_skia::Pixmap::new(20, 20).unwrap();
    image.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
    image.save_png(&path).unwrap();
    for leaf in [super::image::<()>(&path, true), icon(path.to_str().unwrap(), 20.0)] {
        let leaf = leaf.with(|s| {
            s.width = Some(20.0);
            s.height = Some(20.0);
            s.radius = Radius::all(8.0);
        });
        let el = scroll("clip", column(vec![block(20.0, 5.0), leaf])).with(|s| {
            s.padding = Edges::trbl(3.0, 0.0, 0.0, 7.0);
        });
        let pm = super::render_pixmap(&el, 27, 28, None).unwrap();
        assert_eq!(pm.pixel(7, 8).unwrap().alpha(), 0);
        assert_eq!(pm.pixel(17, 18).unwrap().red(), 255);
        assert_eq!(pm.pixel(0, 0).unwrap().alpha(), 0);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn overhanging_text_keeps_its_logical_origin_inside_opacity_layers() {
    let build = |opacity| text::<()>("\u{f327}").with(|s| {
        s.font_size = Some(48.0);
        s.opacity = opacity;
    });
    let normal = build(1.0);
    let n = lay(&normal, 100.0, 100.0);
    let bounds = super::paint::paint_bounds(&normal, &n).unwrap();
    let full = super::render_pixmap(&normal, 100, 100, None).unwrap();
    let faded = super::render_pixmap(&build(0.5), 100, 100, None).unwrap();
    let mut overflow = false;
    for y in 0..100 {
        for x in 0..100 {
            let a = full.pixel(x, y).unwrap().alpha();
            let b = faded.pixel(x, y).unwrap().alpha();
            assert!((b as f32 - a as f32 * 0.5).abs() <= 1.0);
            if a > 0 {
                assert!(bounds.contains(x as f32, y as f32));
                overflow |= x as f32 >= n.rect.right();
            }
        }
    }
    assert!(overflow, "the regression glyph must overhang its advance box");
}

#[test]
fn bottom_border_preserves_unbordered_rounded_corners() {
    let el: E = block(40.0, 30.0).with(|s| {
        s.radius = Radius::all(10.0);
        s.border_sides = Some(Edges::trbl(0.0, 0.0, 2.0, 0.0));
        s.border_color = Some(Color::hex(0xffffff));
    });
    let pm = super::render_pixmap(&el, 40, 30, None).unwrap();
    for x in 0..40 {
        for y in 0..10 {
            assert_eq!(pm.pixel(x, y).unwrap().alpha(), 0, "unexpected top/side border at {x},{y}");
        }
    }
    assert_eq!(pm.pixel(20, 29).unwrap().alpha(), 255);
}

#[test]
fn hidpi_render_size_position_hit_testing_and_shape() {
    let scale = super::scale::Scale::new(1.6);
    let make = || row::<()>(vec![block(20.0, 10.0)
        .halign(Align::Start).valign(Align::Start)
        .with(|s| { s.background = Some(Color::rgb(255, 0, 0)); s.margin = Edges::trbl(7.0, 0.0, 0.0, 11.0); })]);
    let path = std::env::temp_dir().join(format!("aylur-hidpi-{}.png", std::process::id()));
    super::render_to_png_scaled(make(), 100, 50, scale, None, &path).unwrap();
    let image = image::open(&path).unwrap().to_rgba8();
    std::fs::remove_file(path).unwrap();
    assert_eq!(image.dimensions(), (160, 80));
    // (11, 7) logical => (18, 11) device, with a 32x16 device box.
    assert_eq!(image.get_pixel(18, 11).0, [255, 0, 0, 255]);
    assert_eq!(image.get_pixel(49, 26).0, [255, 0, 0, 255]);
    for (x, y) in [(17, 11), (18, 10), (50, 11), (18, 27)] {
        assert_eq!(image.get_pixel(x, y).0, [0, 0, 0, 0]);
    }
    let mut el = make();
    scale.element(&mut el);
    let mut cx = Ctx { scale, ..Ctx::default() };
    let n = Layouter::new(&mut cx, &ViewState::default()).layout(&el, 160.0, 80.0);
    assert_eq!(n.children[0].rect, r(18.0, 11.0, 32.0, 16.0));
    assert_eq!(hit_test(&n, 18.0, 11.0), Some(vec![0]));
    assert_eq!(hit_test(&n, 50.0, 11.0), Some(vec![]));
    let mut rects = Vec::new();
    super::layout::content_rects(&el, &n, &mut rects);
    assert_eq!(rects, vec![r(18.0, 11.0, 32.0, 16.0)]);
}

#[test]
fn scale_one_preserves_fractional_styles_and_render() {
    let make = || text::<()>("Scale 1.0").with(|s| {
        s.font_size = Some(18.2);
        s.padding = Edges::all(3.7);
        s.margin = Edges::all(0.5);
        s.radius = Radius::all(4.5);
        s.border_width = 0.5;
        s.background = Some(Color::rgb(20, 30, 40));
    });
    let original = make();
    let mut converted = make();
    super::scale::Scale::default().element(&mut converted);
    assert_eq!(original.style, converted.style);
    let before = super::render_pixmap(&original, 140, 60, None).unwrap();
    let after = super::render_pixmap(&converted, 140, 60, None).unwrap();
    assert_eq!(before.data(), after.data());
}
