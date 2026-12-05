//! Tray, after Ambxst's `modules/bar/systray/SysTray.qml`: the bar only shows
//! a chevron pill; clicking it opens a small popup anchored to the chevron
//! with every item in a grid (up to 5 columns). The chevron points to where
//! the popup opens and flips while it is open. No visible items: no pill.
use super::{BarPos, Msg, State, LEFT_DOCK, TOP_RESERVED};
use crate::services::tray::{Action, Item};
use crate::theme::{self, POPUP_SPACER_LEFT, POPUP_SPACER_TOP, WM_GAPS};
use crate::ui;
use serde_json::Value;
use ui::{Align, Edges, Element};

/// Popup window name (`aylur-shell toggle systray`).
pub const POPUP: &str = "systray";
const CHEVRON_KEY: &str = "tray-chevron";
/// Ambxst: 20 px chevron box, 20 px icons 8 px apart, 10 px popup padding,
/// at most 5 columns. Its caret is Phosphor-Bold at 14 px; the thinner
/// Nerd Font chevron needs 18 px to look the same size.
const CHEVRON: f32 = 20.0;
const CARET: f32 = 18.0;
const ICON: f32 = 20.0;
const GAP: f32 = 8.0;
const PAD: f32 = 10.0;
const COLUMNS: usize = 5;
// Nerd Fonts md-chevron-{down,left,right,up} (Ambxst: Phosphor carets).
const DOWN: &str = "\u{f0140}";
const LEFT: &str = "\u{f0141}";
const RIGHT: &str = "\u{f0142}";
const UP: &str = "\u{f0143}";

/// Items shown (Passive ones are hidden).
pub fn items(st: &State) -> Vec<Item> {
    let items: Vec<Item> =
        serde_json::from_value(st.topic("tray")["items"].clone()).unwrap_or_default();
    items.into_iter().filter(Item::visible).collect()
}

fn icon(i: &Item) -> Element<Msg> {
    let icon = if let Some(path) = &i.icon.png_path {
        ui::image(path, false)
    } else {
        let name = i.icon.name.as_deref().unwrap_or("application-x-executable");
        // App-private themes commonly supply a flat directory. Standard icon
        // names continue through the engine's existing freedesktop lookup.
        let local = i.icon.theme_path.as_ref().and_then(|d| {
            ["png", "svg"]
                .iter()
                .map(|ext| std::path::Path::new(d).join(format!("{name}.{ext}")))
                .find(|p| p.is_file())
        });
        match local {
            Some(path) => ui::image(path, false),
            None => ui::icon(name, ICON),
        }
    };
    icon.with(|s| {
        s.width = Some(ICON);
        s.height = Some(ICON);
    })
}

fn item(i: Item) -> Element<Msg> {
    let key = format!("{}{}", i.service, i.path);
    let scroll_key = key.clone();
    // Half the grid gap on each side, so the hover highlight covers the gap.
    ui::row(vec![icon(&i)])
        .with(|s| {
            s.padding = Edges::all(GAP / 2.0);
            s.radius = ui::Radius::all(6.0);
        })
        .hover(ui::Style {
            background: Some(theme::hover()),
            ..Default::default()
        })
        .tooltip(i.title)
        .key(format!("tray-{key}"))
        .on_click(Msg::Tray(key.clone(), Action::Activate))
        .on_middle_click(Msg::Tray(key.clone(), Action::Secondary))
        .on_right_click(Msg::Tray(key, Action::Menu(0)))
        .on_scroll(move |d| {
            Msg::Tray(
                scroll_key.clone(),
                Action::Scroll(if d == ui::ScrollDir::Up { 120 } else { -120 }),
            )
        })
}

/// Chevron pill for the bar, `None` without visible items.
pub fn bar(st: &State, vertical: bool) -> Option<Element<Msg>> {
    if items(st).is_empty() {
        return None;
    }
    let open = st.open.contains(POPUP);
    // Points to where the popup opens; flipped while open (Ambxst rotates it 180°).
    let glyph = match (vertical, open) {
        (true, false) => RIGHT,
        (true, true) => LEFT,
        (false, false) => DOWN,
        (false, true) => UP,
    };
    // Vertical bar: Phosphor-Bold carets, like the rest of its icons.
    let (glyph, font, size) = match (vertical, open) {
        (true, false) => ("\u{e13a}", Some(ui::Font::Icons), CARET * 0.85),
        (true, true) => ("\u{e138}", Some(ui::Font::Icons), CARET * 0.85),
        _ => (glyph, None, CARET),
    };
    let caret = ui::text(glyph)
        .with(|s| {
            s.font = font;
            s.font_size = Some(size);
            // White like the rest of the bar (design 2), not the accent blue.
            s.color = Some(theme::fg());
            s.opacity = if open { 1.0 } else { 0.8 };
        })
        .halign(Align::Center)
        .valign(Align::Center);
    let highlight = theme::hover();
    let chevron = ui::row(vec![caret.expand(true)])
        .with(|s| {
            s.min_width = Some(CHEVRON);
            s.min_height = Some(CHEVRON);
            s.radius = ui::Radius::all(6.0);
            if open {
                s.background = Some(highlight);
            }
        })
        .hover(ui::Style {
            background: Some(highlight),
            ..Default::default()
        })
        .key(CHEVRON_KEY)
        .tooltip("Bandeja del sistema")
        .on_click(Msg::Toggle(POPUP));
    let (normal, _, _) = theme::button(false, theme::PANEL_BUTTON_RADIUS);
    Some(
        ui::row(vec![chevron.expand(true)])
            .style(normal)
            .with(|s| s.padding = Edges::all(4.0)),
    )
}

/// Where the overflow popup sits: (x, y, w, h) of its outer box, the
/// floating_widget margin included, in screen coordinates.
fn popup_box(st: &State, screen: ui::Screen) -> (f32, f32, f32, f32) {
    let n = items(st).len();
    let cols = n.clamp(1, COLUMNS);
    let rows = n.div_ceil(cols).max(1);
    let cell = ICON + GAP;
    let pad = PAD - GAP / 2.0;
    let w = cols as f32 * cell + 2.0 * (pad + WM_GAPS);
    let h = rows as f32 * cell + 2.0 * (pad + WM_GAPS);
    let (sw, sh) = (screen.width as f32, screen.height as f32);
    match st.pos {
        BarPos::Top => {
            let bar = super::bar::horizontal(st);
            let x = ui::locate(&bar, sw, TOP_RESERVED as f32, CHEVRON_KEY)
                .map_or(sw - w, |(x, _, cw, _)| x + cw / 2.0 - w / 2.0);
            (x.clamp(0.0, (sw - w).max(0.0)).round(), POPUP_SPACER_TOP, w, h)
        }
        BarPos::Left => {
            let bar = super::bar::vertical(st);
            let y = ui::locate(&bar, LEFT_DOCK as f32, sh, CHEVRON_KEY)
                .map_or(sh - h, |(_, y, _, ch)| y + ch / 2.0 - h / 2.0);
            (POPUP_SPACER_LEFT, y.clamp(0.0, (sh - h).max(0.0)).round(), w, h)
        }
    }
}

/// Overflow popup: the item grid centred on the chevron along the bar.
pub fn popup(st: &State, screen: ui::Screen) -> Element<Msg> {
    let items = items(st);
    let cols = items.len().clamp(1, COLUMNS);
    let rows = items.len().div_ceil(cols).max(1);
    let mut it = items.into_iter();
    let grid = (0..rows)
        .map(|_| ui::row(it.by_ref().take(cols).map(item).collect()))
        .collect();
    let cell = ICON + GAP;
    let pad = PAD - GAP / 2.0;
    // Outer box of the panel, floating_widget margin included.
    let w = cols as f32 * cell + 2.0 * (pad + WM_GAPS);
    let h = rows as f32 * cell + 2.0 * (pad + WM_GAPS);
    let panel = ui::column(grid)
        .style(theme::floating_widget(true, pad))
        .with(|s| s.radius = ui::Radius::all(theme::RADII))
        .on_click(Msg::Many(vec![]))
        .halign(Align::Start)
        .valign(Align::Start);
    // `st.screen` only changes on RandR events; the engine passes the real size.
    let (x, y, _, _) = popup_box(st, screen);
    debug_assert!(w > 0.0 && h > 0.0);
    let padding = Edges::trbl(y, 0.0, 0.0, x);
    ui::row(vec![panel.expand(true)])
        .with(|s| s.padding = padding)
        .on_click(Msg::Close(POPUP))
}
fn rows(node: &Value, key: &str, depth: usize, out: &mut Vec<Element<Msg>>) {
    if depth > 16 {
        return;
    }
    let Some(children) = node["children"].as_array() else {
        return;
    };
    for n in children {
        if n["visible"] == false {
            continue;
        }
        if n["separator"] == true {
            out.push(ui::row(vec![]).with(|s| {
                s.height = Some(1.0);
                s.background = Some(theme::popover_border_color());
                s.margin = Edges::all(4.0);
            }));
            continue;
        }
        let id = n["id"].as_i64().unwrap_or(0) as i32;
        let enabled = n["enabled"] != false;
        let toggle = n["toggle"].as_str().unwrap_or("");
        let mark = if n["checked"] == true {
            if toggle == "radio" {
                "●"
            } else {
                "✓"
            }
        } else {
            " "
        };
        let label = n["label"]
            .as_str()
            .unwrap_or("")
            .replace("__", "\0")
            .replace('_', "")
            .replace('\0', "_");
        let submenu =
            n["submenu"] == true || n["children"].as_array().is_some_and(|a| !a.is_empty());
        let mut row = ui::row(vec![
            ui::text(mark).with(|s| s.width = Some(18.0)),
            ui::text(label).halign(Align::Start).expand(true),
            ui::text(if submenu { "›" } else { "" }),
        ])
        .with(|s| {
            s.padding = Edges::trbl(6.0, 10.0, 6.0, 10.0 + depth as f32 * 10.0);
            s.radius = ui::Radius::all(5.0);
            if !enabled {
                s.opacity = 0.45;
            }
        });
        if enabled {
            row = row
                .hover(ui::Style {
                    background: Some(theme::hover()),
                    ..Default::default()
                })
                .on_click(if submenu {
                    Msg::Tray(key.into(), Action::Menu(id))
                } else {
                    Msg::Many(vec![
                        Msg::Tray(key.into(), Action::Click(id)),
                        Msg::Close("tray_menu"),
                    ])
                });
        }
        out.push(row);
    }
}
pub fn menu(st: &State, screen: ui::Screen) -> Element<Msg> {
    let data = st.topic("tray_menu");
    let mut children = vec![ui::text(data["title"].as_str().unwrap_or("")).with(|s| {
        s.font_weight = Some(ui::FontWeight::Bold);
        s.padding = Edges::all(6.0);
    })];
    if data["root"]["id"].as_i64().unwrap_or(0) != 0 {
        children.push(
            ui::text("‹ Atrás")
                .on_click(Msg::Tray(
                    data["key"].as_str().unwrap_or("").into(),
                    Action::Menu(0),
                ))
                .with(|s| s.padding = Edges::all(6.0)),
        );
    }
    rows(
        &data["root"],
        data["key"].as_str().unwrap_or(""),
        0,
        &mut children,
    );
    let content = ui::column(children);
    let count = data["root"]["children"].as_array().map_or(0, Vec::len);
    let content = if count > 12 {
        ui::scroll("tray-menu-scroll", content)
            .with(|s| s.height = Some((screen.height as f32 - 130.0).max(120.0)))
    } else {
        content
    };
    // The managed transparent canvas receives Escape. Only its outside
    // area closes the popup; the panel consumes clicks on disabled rows/gaps.
    let panel = ui::row(vec![content.expand(true)])
        .style(theme::floating_widget(true, 6.0))
        .on_click(Msg::Many(vec![]))
        .with(|s| {
            s.min_width = Some(220.0);
            s.max_width = Some(420.0);
        });
    // Next to the overflow popup the item lives in: to its right with the
    // bottoms lined up (vertical bar, the tray is low on the screen), or
    // under it (top bar). The popups' margins overlap by one WM_GAPS.
    let (x, y, w, h) = popup_box(st, screen);
    let (padding, valign) = match st.pos {
        BarPos::Left => {
            let bottom = (screen.height as f32 - (y + h)).max(0.0);
            (Edges::trbl(0.0, 0.0, bottom, x + w - WM_GAPS), Align::End)
        }
        BarPos::Top => (Edges::trbl(y + h - WM_GAPS, 0.0, 0.0, x), Align::Start),
    };
    ui::row(vec![panel.halign(Align::Start).valign(valign).expand(true)])
    .with(|s| s.padding = padding)
    .on_click(Msg::Close("tray_menu"))
}
