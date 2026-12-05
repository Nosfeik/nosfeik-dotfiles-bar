//! Volume osd, caps lock osd and notification popups:
//! eww/yuck/windows/{osd,notifications}.yuck, eww/yuck/widgets/notification.yuck,
//! the `lock_osd` widget of eww/yuck/windows/tools.yuck, and
//! eww/scss/windows/{osd,notifications}.scss, eww/scss/widgets/notification.scss.

use serde_json::Value;

use super::bar::{gtrbl, gvh, json_bool, json_f64, json_list, json_str, px};
use super::{BarPos, Msg, State};
use crate::theme::{self, accent_fg, bg, fg, yellow};
use crate::ui::{
    column, overlay, row, spacer, text, Align, Edges, Element,
    FontWeight, Radius,
};

const EM: f32 = theme::FONT_SIZE;
const CAPS: &str = "\u{f0632}";

/// Volume osd, a grey pill centered on the right edge: icon on top, a thin
/// vertical trough in the middle and the level (or "Mute") at the bottom.
/// Brightness uses the same pill when the last osd event was a brightness one.
pub fn volume(st: &State) -> Element<Msg> {
    if json_str(st.topic("osd"), "kind") == "profile" {
        return profile(st);
    }
    if json_str(st.topic("osd"), "kind") == "brightness" {
        let raw = json_f64(st.topic("brightness"), "level");
        let icon = match raw as i64 {
            67.. => "\u{f00e0}",
            34..=66 => "\u{f00df}",
            _ => "\u{f00de}",
        };
        return pill(icon, raw, false);
    }
    let vol = st.topic("volume");
    pill(json_str(vol, "icon"), json_f64(vol, "level"), json_bool(vol, "muted"))
}

/// Profile osd (Fn+F5): Quiet / Balanced / Performance in a capsule at the
/// bottom center, the active one filled.
fn profile(st: &State) -> Element<Msg> {
    let rog = st.topic("rog");
    let active = rog.get("profile").and_then(Value::as_u64);
    let seg_h = px(2.7 * EM);
    let segs = [(2u64, "\u{f032a}"), (0, "\u{f05d1}"), (1, "\u{f140b}")]
        .into_iter()
        .map(|(id, glyph)| {
            let on = active == Some(id);
            let color = if on { bg() } else { fg().transparentize(0.35) };
            row(vec![
                text(glyph).with(|s| {
                    s.font_size = Some(px(1.15 * EM));
                    s.margin = Edges::trbl(0.0, px(0.45 * EM), 0.0, 0.0);
                }),
                text(super::rog::short_profile(id)).with(|s| {
                    s.font_size = Some(px(0.95 * EM));
                    if on {
                        s.font_weight = Some(FontWeight::Bold);
                    }
                }),
            ])
            .with(|s| {
                s.height = Some(seg_h);
                s.padding = Edges::trbl(0.0, px(1.0 * EM), 0.0, px(1.0 * EM));
                s.radius = Radius::all(seg_h / 2.0);
                s.color = Some(color);
                if on {
                    s.background = Some(fg());
                }
                s.margin = Edges::trbl(0.0, px(0.15 * EM), 0.0, px(0.15 * EM));
            })
            .valign(Align::Center)
        })
        .collect::<Vec<_>>();
    let mut style = theme::floating_widget(true, px(0.35 * EM));
    style.radius = Radius::all(seg_h / 2.0 + px(0.35 * EM));
    style.shadows.push(theme::inset_border_pub(fg().transparentize(0.88)));
    style.margin = Edges::trbl(0.0, 0.0, px(3.0 * EM), 0.0);
    let widget = row(segs).style(style).halign(Align::Center).valign(Align::End);
    overlay(vec![widget])
}

fn pill(icon_glyph: &str, raw: f64, muted: bool) -> Element<Msg> {
    let level = (raw / 100.0).clamp(0.0, 1.0) as f32;
    let (w, h) = (px(3.0 * EM), px(14.0 * EM));
    let pad = px(0.7 * EM);
    let (icon_h, label_h, gap) = (px(1.6 * EM), px(1.3 * EM), px(0.6 * EM));
    let trough_w = px(0.6 * EM);
    let trough_h = h - 2.0 * pad - icon_h - label_h - 2.0 * gap;
    let fill_color = if muted { fg().transparentize(0.65) } else { fg() };
    let fill_h = if level > 0.0 { (trough_w + (trough_h - trough_w) * level).round() } else { 0.0 };
    let trough = column(vec![
        spacer(),
        row(vec![]).with(|s| {
            s.width = Some(trough_w);
            s.height = Some(fill_h);
            s.radius = Radius::all(trough_w / 2.0);
            s.background = Some(fill_color);
        }),
    ])
    .with(|s| {
        s.width = Some(trough_w);
        s.height = Some(trough_h);
        s.radius = Radius::all(trough_w / 2.0);
        s.background = Some(fg().transparentize(0.86));
        s.margin = Edges::trbl(gap, 0.0, gap, 0.0);
    })
    .halign(Align::Center);
    let icon = text(icon_glyph)
        .with(|s| {
            s.font_size = Some(px(1.3 * EM));
            s.height = Some(icon_h);
            s.color = Some(fg());
        })
        .halign(Align::Center);
    let label = text(if muted { "Mute".to_string() } else { format!("{}%", raw.round() as i64) })
        .with(|s| {
            s.font_size = Some(px(0.85 * EM));
            s.font_weight = Some(FontWeight::Bold);
            s.height = Some(label_h);
            s.color = Some(fg());
        })
        .halign(Align::Center);
    let mut style = theme::floating_widget(true, 0.0);
    style.padding = Edges::trbl(pad, 0.0, pad, 0.0);
    style.radius = Radius::all(w / 2.0);
    style.background = Some(bg());
    style.shadows.push(theme::inset_border_pub(fg().transparentize(0.88)));
    let widget = column(vec![icon, trough, label])
        .style(style)
        .with(|s| {
            s.width = Some(w);
            s.height = Some(h);
        })
        .halign(Align::End)
        .valign(Align::Center);
    overlay(vec![widget])
}

/// `lock_osd` (tools.yuck): Caps Lock state, screen center.
pub fn lock(st: &State) -> Element<Msg> {
    let ev = st.topic("lock_osd");
    let caps = match ev.get("caps").and_then(Value::as_bool) {
        Some(c) => c,
        None => json_bool(st.topic("keyboard"), "caps"),
    };
    let badge_font = 1.6 * EM;
    let badge = text(CAPS).with(|s| {
        s.font_size = Some(badge_font);
        s.min_width = Some(px(1.8 * badge_font));
        s.min_height = Some(px(1.8 * badge_font));
        s.margin = gtrbl(0.0, badge_font, 0.0, 0.0);
        s.radius = Radius::all(theme::RADII);
        s.background = Some(if caps { yellow() } else { theme::button_bg() });
        if caps {
            s.color = Some(accent_fg());
        }
    });
    let label = text(if caps {
        "Bloq Mayús activado"
    } else {
        "Bloq Mayús desactivado"
    })
    .with(|s| s.font_size = Some(1.15 * EM));
    let widget = row(vec![badge, label])
        .style(theme::floating_widget(true, 0.0))
        .with(|s| s.padding = gvh(EM, 1.4 * EM))
        .halign(Align::Center)
        .valign(Align::Center);
    overlay(vec![widget])
}

/// `notifications_popup`: popups stacked at the top center, below the top bar.
pub fn notifications(st: &State) -> Element<Msg> {
    let hovered = st.ui("notifications_popup_hover");
    let cards: Vec<Element<Msg>> = json_list(st.topic("notifications"), "popups")
        .iter()
        .map(|n| super::notification::card(n, true, hovered != 0 && json_f64(n, "id") as i64 == hovered))
        .collect();
    // Top bar: centered under it. Left bar: top-left, next to the bar, so
    // the toasts slide out of it (picom animates them from the left).
    let (margin, halign) = if st.pos == BarPos::Top {
        (Edges::trbl(super::TOP_RESERVED as f32, 0.0, 0.0, 0.0), Align::Center)
    } else {
        (Edges::trbl(theme::WM_GAPS * 0.5, 0.0, 0.0, super::LEFT_DOCK as f32), Align::Start)
    };
    let list = column(cards)
        .with(|s| {
            s.margin = margin;
            s.color = Some(fg());
        })
        .halign(halign)
        .valign(Align::Start);
    overlay(vec![list])
}
