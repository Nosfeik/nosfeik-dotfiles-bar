//! Vertical (left) and horizontal (top) bar: eww/yuck/windows/{vbar,hbar}.yuck,
//! eww/yuck/widgets/bar_widgets.yuck, eww/scss/windows/{vbar,hbar}.scss,
//! eww/scss/widgets/bar_widget.scss and the "option C" groups of eww/i3.scss.
//!
//! GTK resolves `em` in paddings/margins against the element's own font
//! size, so values below are written as `em * <font size of that element>`.

use super::qsnoti::ph;
use serde_json::Value;

use super::{Msg, State};
use crate::theme::{self, bg, fg, green, magenta, orange, red, yellow};
use crate::ui::{
    center_box, column, rotated_text, row, slider, text, Align, Color, Direction, Edges, Element,
    FontWeight, Radius, ScrollDir, Shadow,
};

// Aylur's `* { font-size: 14px }` matches every node, so a font-size set on
// a container is not inherited: every label is 14px unless a rule names it,
// and `em` font sizes are relative to the (14px) parent.
const EM: f32 = theme::FONT_SIZE;
/// `.vpanel .icon { font-size: 1.3em }`
const V_ICON: f32 = EM * 1.3;
/// Labels of the horizontal bar (`.hpanel { font-size: 1.1em }` only sizes
/// the panel node itself).
const H_FONT: f32 = EM;
/// `.hpanel`'s own font size: only its `min-height: 2.2em` uses it.
const H_PANEL_FONT: f32 = EM * 1.1;
/// `.hpanel .button .icon { font-size: 1.2em }`
const H_ICON: f32 = EM * 1.2;

const LAUNCHER: &str = "\u{f327}";
/// Avatar shown instead of LAUNCHER when present in the assets dir.
const AVATAR: &str = "avatar.png";
/// Avatar diameter relative to the icon font size.
const AVATAR_SCALE: f32 = 1.25;
const POWER: &str = "\u{f011}";
// Focused workspace: ghost; the rest keep Aylur's circles.
/// Ghost on the focused and occupied workspaces, circle on empty ones.
const WS_GHOST: &str = "\u{f02a0}";
const WS_EMPTY: &str = "\u{f10c}";
/// Focused but empty workspace: the same circle with a dot in the middle.
const WS_EMPTY_ACTIVE: &str = "\u{f192}";
const KEYBOARD: &str = "\u{f030c}";
// Phosphor (Font::Icons), the line icons of Ambxst, for the vertical bar.
const PH_CLIPBOARD: &str = "\u{e196}";
const PH_DISPLAY: &str = "\u{e32e}"; // monitor
const PH_WALLPAPERS: &str = "\u{e2ca}";
const PH_PICKER: &str = "\u{e568}";
const PH_POWER: &str = "\u{e3da}"; // power
const CLIPBOARD: &str = "\u{f0147}";
const DISPLAY: &str = "\u{f0379}";
const WALLPAPERS: &str = "\u{f0e09}";
const PICKER: &str = "\u{f020a}";
const PREV: &str = "\u{f04ae}";
const PAUSE: &str = "\u{f03e6}";
const PLAY: &str = "\u{f040d}";
const NEXT: &str = "\u{f04ad}";

const PICKER_CMD: &str = "pkill -x xcolor; xcolor | xclip -r -selection clipboard";

// ---------------------------------------------------------------- gtk lengths

/// GTK3 turns CSS box lengths (margin, padding, border, min-size) into whole
/// pixels: values under 1 are rounded up, the rest truncated
/// (`get_number()` in gtkcssgadget.c). `.4em` at 14px is 5px, not 5.6.
pub(super) fn px(v: f32) -> f32 {
    if v < 1.0 {
        v.ceil()
    } else {
        v.floor()
    }
}
pub(super) fn gvh(v: f32, h: f32) -> Edges {
    Edges::vh(px(v), px(h))
}
pub(super) fn gall(v: f32) -> Edges {
    Edges::all(px(v))
}
pub(super) fn gtrbl(t: f32, r: f32, b: f32, l: f32) -> Edges {
    Edges::trbl(px(t), px(r), px(b), px(l))
}

// ---------------------------------------------------------------- json

pub(super) fn json_str<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}
pub(super) fn json_f64(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}
pub(super) fn json_bool(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}
pub(super) fn json_list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
/// Numbers (or numeric strings) as text, like eww interpolation.
fn json_text(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn scroll_word(d: ScrollDir) -> String {
    match d {
        ScrollDir::Up => "up".into(),
        ScrollDir::Down => "down".into(),
    }
}

fn run(words: &[&str]) -> Msg {
    Msg::Run(words.iter().map(|w| (*w).to_owned()).collect())
}

// ---------------------------------------------------------------- pieces

fn label(t: impl Into<String>, size: f32) -> Element<Msg> {
    text(t).with(|s| s.font_size = Some(size))
}

fn ph_volume(vol: &Value) -> &'static str {
    let level = json_f64(vol, "level");
    if json_bool(vol, "muted") {
        "\u{e45c}"
    } else if level <= 0.0 {
        "\u{e44e}"
    } else if level < 50.0 {
        "\u{e44c}"
    } else {
        "\u{e44a}"
    }
}

fn ph_network(net: &Value) -> &'static str {
    match (json_str(net, "type"), json_str(net, "style")) {
        ("wired", _) => "\u{edde}",
        ("wifi", "high") => "\u{e4ea}",
        ("wifi", "medium") => "\u{e4ee}",
        ("wifi", _) => "\u{e4ec}",
        _ => "\u{e4f2}",
    }
}

fn ph_battery(b: &super::battery::Battery) -> &'static str {
    // Horizontal battery glyphs (battery-*), not the battery-vertical-* ones.
    if b.status == "Charging" || b.status == "Full" {
        return "\u{e0ba}"; // battery-charging
    }
    match b.percent as i64 {
        90.. => "\u{e0c0}",      // battery-full
        60..=89 => "\u{e0c2}",   // battery-high
        35..=59 => "\u{e0c6}",   // battery-medium
        10..=34 => "\u{e0c4}",   // battery-low
        _ => "\u{e0c8}",         // battery-warning
    }
}

/// GTK button: a bin whose child takes the whole allocation.
fn button(child: Element<Msg>, flat: bool, radius: f32, msg: Option<Msg>) -> Element<Msg> {
    let (normal, hover, active) = theme::button(flat, radius);
    let e = row(vec![child.expand(true)])
        .style(normal)
        .hover(hover)
        .pressed(active);
    match msg {
        Some(m) => e.on_click(m),
        None => e,
    }
}

/// `button($interactive: false)`: the look without hover/active.
fn group(dir: Direction, children: Vec<Element<Msg>>) -> Element<Msg> {
    let (normal, _, _) = theme::button(false, theme::PANEL_BUTTON_RADIUS);
    crate::ui::flex(dir, 0.0, false, children).style(normal)
}

/// Color set by a more specific rule after the mixin (`&.launcher { color }`),
/// so hover/active keep it.
fn keep_color(mut e: Element<Msg>, c: Color) -> Element<Msg> {
    e.style.color = Some(c);
    if let Some(h) = e.hover.as_mut() {
        h.color = None;
    }
    if let Some(p) = e.pressed.as_mut() {
        p.color = None;
    }
    e
}

/// `.group-divider` (i3.scss): 1 px line, orientation of the block.
fn divider(vertical_bar: bool) -> Element<Msg> {
    row(vec![]).with(|s| {
        s.background = Some(fg().transparentize(0.82));
        if vertical_bar {
            s.min_height = Some(1.0);
            s.margin = gvh(0.15 * EM, 0.6 * EM);
        } else {
            s.min_width = Some(1.0);
            s.margin = gvh(0.45 * H_FONT, 0.15 * H_FONT);
        }
    })
}

fn player_color(name: &str) -> Option<Color> {
    match name {
        "spotify" => Some(green()),
        "firefox" => Some(orange()),
        "mpv" => Some(magenta()),
        _ => None,
    }
}

/// `panel_separator`: a row of dots spread over the width.
fn separator(n: usize, dot: f32, color: Color) -> Element<Msg> {
    row((0..n)
        .map(|_| {
            row(vec![])
                .with(|s| {
                    s.min_width = Some(px(dot));
                    s.min_height = Some(px(dot));
                    s.radius = Radius::all(theme::RADII);
                    s.background = Some(color);
                })
                .halign(Align::Center)
                .valign(Align::Center)
                .expand(true)
        })
        .collect())
}

// ---------------------------------------------------------------- shared blocks

struct Bar<'a> {
    st: &'a State,
    vertical: bool,
}

impl Bar<'_> {
    fn icon_size(&self) -> f32 {
        if self.vertical {
            V_ICON
        } else {
            H_ICON
        }
    }

    fn launcher(&self) -> Element<Msg> {
        let pad = if self.vertical {
            gall(0.4 * V_ICON)
        } else {
            gvh(0.0, 0.7 * H_ICON)
        };
        let size = self.icon_size();
        let avatar = super::assets_dir().join(AVATAR);
        let child = if avatar.is_file() {
            // The glyph stays as an invisible sizer so the bar keeps its footprint.
            let sizer = label(LAUNCHER, size).with(|s| s.color = Some(Color::TRANSPARENT));
            let img = crate::ui::image(avatar, true)
                .with(|s| {
                    s.width = Some(size * AVATAR_SCALE);
                    s.height = Some(size * AVATAR_SCALE);
                    s.radius = Radius::all(size * AVATAR_SCALE / 2.0);
                })
                .halign(Align::Center)
                .valign(Align::Center);
            crate::ui::overlay(vec![sizer, img])
                .with(|s| s.padding = pad)
                .hover(crate::ui::Style {
                    opacity: 0.85,
                    ..crate::ui::Style::new()
                })
                .pressed(crate::ui::Style {
                    opacity: 0.7,
                    ..crate::ui::Style::new()
                })
        } else {
            label(LAUNCHER, size).with(|s| s.padding = pad)
        };
        keep_color(
            button(
                child,
                true,
                theme::PANEL_BUTTON_RADIUS,
                Some(Msg::Toggle("app_launcher")),
            ),
            theme::accent(),
        )
        .tooltip("Aplicaciones")
    }

    fn workspaces(&self) -> Element<Msg> {
        let wm = self.st.topic("wm");
        let active = json_f64(wm, "active") as i64;
        let size = self.icon_size();
        let buttons: Vec<Element<Msg>> = json_list(wm, "workspaces")
            .iter()
            .map(|w| {
                let id = json_f64(w, "id") as i64;
                let occupied = json_f64(w, "windows") > 0.0;
                let is_active = id == active;
                let glyph = if occupied {
                    WS_GHOST
                } else if is_active {
                    WS_EMPTY_ACTIVE
                } else {
                    WS_EMPTY
                };
                let (color, hover) = if is_active {
                    (fg(), fg())
                } else if occupied {
                    (fg().transparentize(0.18), fg())
                } else {
                    (fg().transparentize(0.34), fg().transparentize(0.18))
                };
                let mut b = row(vec![label(glyph, size).expand(true)])
                    .with(|s| s.color = Some(color))
                    .hover(crate::ui::Style {
                        color: Some(hover),
                        ..crate::ui::Style::new()
                    })
                    .pressed(crate::ui::Style {
                        color: Some(theme::accent()),
                        ..crate::ui::Style::new()
                    })
                    .on_click(run(&["workspace", &id.to_string()]))
                    .valign(Align::Center);
                if !self.vertical {
                    b = b.with(|s| s.margin = gall(2.0));
                }
                b
            })
            .collect();
        let pad = if self.vertical {
            gvh(0.2 * EM, 0.4 * EM)
        } else {
            gvh(0.0, 0.7 * H_FONT)
        };
        let dir = if self.vertical {
            Direction::Column
        } else {
            Direction::Row
        };
        crate::ui::flex(dir, 0.0, false, buttons).with(|s| s.padding = pad)
    }

    /// `panel_nav`: launcher | workspaces.
    fn nav(&self) -> Element<Msg> {
        let dir = if self.vertical {
            Direction::Column
        } else {
            Direction::Row
        };
        group(
            dir,
            vec![self.launcher(), divider(self.vertical), self.workspaces()],
        )
    }

    /// `panel_mode`: i3 binding mode, hidden in "default".
    fn mode(&self) -> Option<Element<Msg>> {
        let mode = json_str(self.st.topic("wm"), "mode");
        if mode.is_empty() || mode == "default" {
            return None;
        }
        let font = if self.vertical { EM } else { H_FONT };
        let pad = if self.vertical {
            gall(0.4 * font)
        } else {
            gvh(0.0, 0.7 * font)
        };
        let angle = if self.vertical { 90.0 } else { 0.0 };
        // "passthrough" = a VM has the focus and gets the Super keys.
        let text = if mode == "passthrough" { "VM" } else { mode };
        let child = rotated_text(text, angle).with(|s| {
            s.padding = pad;
            s.color = Some(fg());
        });
        Some(button(
            child,
            false,
            theme::PANEL_BUTTON_RADIUS,
            Some(run(&["i3", "mode", "default"])),
        ))
    }

    fn keyboard(&self) -> Option<Element<Msg>> {
        let kb = self.st.topic("keyboard");
        let layout = json_str(kb, "layout");
        if layout.is_empty() {
            return None;
        }
        let font = if self.vertical { EM } else { H_FONT };
        let mut parts = Vec::with_capacity(3);
        if !self.vertical {
            parts.push(
                label(KEYBOARD, H_ICON).with(|s| s.margin = gtrbl(0.0, 0.3 * H_ICON, 0.0, 0.0)),
            );
        }
        parts.push(label(json_str(kb, "short"), 0.95 * font));
        if json_bool(kb, "caps") {
            let f = 0.8 * font;
            parts.push(label("A", f).with(|s| {
                s.margin = gall(0.2 * f);
                s.padding = gvh(0.0, 0.3 * f);
                s.min_width = Some(px(f));
                s.radius = Radius::all(theme::RADII * 0.4);
                s.background = Some(yellow());
                s.color = Some(theme::accent_fg());
            }));
        }
        let dir = if self.vertical {
            Direction::Column
        } else {
            Direction::Row
        };
        let pad = if self.vertical {
            gvh(0.2 * EM, 0.4 * EM)
        } else {
            gvh(0.0, 0.7 * H_FONT)
        };
        let inner = crate::ui::flex(dir, 0.0, false, parts)
            .halign(Align::Center)
            .with(|s| s.padding = pad);
        Some(
            button(
                inner,
                true,
                theme::PANEL_BUTTON_RADIUS,
                Some(Msg::Toggle("keyboard")),
            )
            .tooltip(format!("Distribución: {layout}")),
        )
    }

    /// Indicator glyph: Phosphor in the vertical bar, Nerd Font otherwise.
    fn ind_icon(&self, nerd: &str, ph_glyph: &str, size: f32) -> Element<Msg> {
        if self.vertical {
            ph(ph_glyph, size)
        } else {
            label(nerd, size)
        }
    }

    fn tool(&self, glyph: &str, ph_glyph: &str, msg: Msg, tip: String) -> Element<Msg> {
        let pad = if self.vertical {
            gvh(0.2 * V_ICON, 0.4 * V_ICON)
        } else {
            gvh(0.0, 0.45 * H_ICON)
        };
        let icon = if self.vertical {
            ph(ph_glyph, self.icon_size())
        } else {
            label(glyph, self.icon_size())
        };
        button(
            icon.with(|s| s.padding = pad),
            true,
            theme::PANEL_BUTTON_RADIUS,
            Some(msg),
        )
        .tooltip(tip)
    }

    /// One `controls_icon` / `controls_slider`: optional revealed part + icon.
    fn control(&self, reveal: Option<Element<Msg>>, icon: Element<Msg>) -> Element<Msg> {
        let icon = icon.with(|s| s.margin = gvh(0.1 * self.icon_size(), 0.0));
        let mut children = Vec::with_capacity(2);
        if let Some(r) = reveal {
            children.push(r.with(|s| {
                if self.vertical {
                    s.padding.top += px(0.5 * EM);
                } else {
                    s.padding.left += px(0.2 * H_FONT);
                }
            }));
        }
        children.push(icon);
        let dir = if self.vertical {
            Direction::Column
        } else {
            Direction::Row
        };
        let e = crate::ui::flex(dir, 0.0, false, children);
        if self.vertical {
            e
        } else {
            e.with(|s| s.padding = gvh(0.0, 0.3 * H_FONT))
        }
    }

    /// Revealed text of a `controls_icon`.
    fn reveal_label(&self, t: String, rotate: bool) -> Element<Msg> {
        rotated_text(t, if rotate && self.vertical { 90.0 } else { 0.0 })
    }

    /// `panel_controls`: mute, volume, network, notifications.
    fn indicators(&self) -> Element<Msg> {
        let st = self.st;
        let size = self.icon_size();
        let vol = st.topic("volume");
        let sys = st.topic("sys");
        let net = sys.get("network").unwrap_or(&Value::Null);
        let notes = st.topic("notifications");
        let mut controls = Vec::with_capacity(4);

        let mute = vol.get("mute").unwrap_or(&Value::Null);
        if json_str(mute, "state") == "on" {
            let reveal =
                (st.ui("bar_reveal_mute") != 0).then(|| self.reveal_label("Muted".into(), true));
            controls.push(
                self.control(reveal, label(json_str(mute, "icon"), size))
                    .on_hover(|h| Msg::SetUi("bar_reveal_mute", h as i64)),
            );
        }

        let level = json_f64(vol, "level").clamp(0.0, 100.0) as f32 / 100.0;
        let reveal = (st.ui("bar_reveal_volume") != 0).then(|| {
            let dir = if self.vertical {
                Direction::Column
            } else {
                Direction::Row
            };
            let s = slider(level, dir, theme::button_bg(), theme::accent(), EM, |v| {
                Msg::Run(vec![
                    "volume".into(),
                    "set".into(),
                    format!("{:.0}", v * 100.0),
                ])
            });
            if self.vertical {
                s.with(|s| s.min_height = Some(80.0)).halign(Align::Center)
            } else {
                s.with(|s| s.min_width = Some(90.0)).valign(Align::Center)
            }
        });
        controls.push(
            self.control(reveal, self.ind_icon(json_str(vol, "icon"), ph_volume(vol), size))
                .on_hover(|h| Msg::SetUi("bar_reveal_volume", h as i64))
                .on_scroll(|d| Msg::Run(vec!["volume".into(), scroll_word(d)])),
        );

        let net_color = match json_str(net, "style") {
            "none" | "low" => Some(red()),
            // The vertical bar keeps every indicator white, as in the design.
            "high" if !self.vertical => Some(theme::accent()),
            _ => None,
        };
        let reveal = (st.ui("bar_reveal_network") != 0)
            .then(|| self.reveal_label(json_text(net, "label"), true));
        controls.push(
            self.control(reveal, self.ind_icon(json_str(net, "icon"), ph_network(net), size))
                .with(|s| s.color = net_color)
                .on_hover(|h| Msg::SetUi("bar_reveal_network", h as i64)),
        );

        if let Some(battery) = super::battery::Battery::from_sys(sys) {
            let reveal = (st.ui("bar_reveal_battery") != 0)
                .then(|| self.reveal_label(format!("{:.0}%", battery.percent), false));
            controls.push(
                self.control(reveal, self.ind_icon(battery.icon(), ph_battery(&battery), size))
                    .with(|s| s.color = Some(battery.bar_color()))
                    .tooltip(battery.tooltip())
                    .on_hover(|h| Msg::SetUi("bar_reveal_battery", h as i64)),
            );
        }

        let count = json_f64(notes, "count");
        let reveal = (st.ui("bar_reveal_notifications") != 0)
            .then(|| self.reveal_label(json_text(notes, "count"), false));
        controls.push(
            self.control(
                reveal,
                self.ind_icon(
                    json_str(notes, "icon"),
                    if count > 0.0 { "\u{e5e8}" } else { "\u{e0ce}" },
                    size,
                ),
            )
                .with(|s| s.color = (count > 0.0).then_some(yellow()))
                .on_hover(|h| Msg::SetUi("bar_reveal_notifications", h as i64)),
        );

        let (dir, pad) = if self.vertical {
            (Direction::Column, gvh(0.2 * EM, 0.4 * EM))
        } else {
            (Direction::Row, gvh(0.0, 0.7 * H_FONT))
        };
        // Inside the block the indicators are flat and never highlighted.
        crate::ui::flex(dir, 0.0, false, controls)
            .with(|s| {
                s.padding = pad;
                s.radius = Radius::all(theme::PANEL_BUTTON_RADIUS);
            })
            .on_click(Msg::Toggle("quicksettings"))
    }

    /// `panel_system`: keyboard | tools | indicators.
    fn system(&self) -> Element<Msg> {
        let mut children = Vec::with_capacity(9);
        if let Some(k) = self.keyboard() {
            children.push(k);
            // Vertical bar: no dividers, the indicators get their own capsule.
            if !self.vertical {
                children.push(divider(self.vertical));
            }
        }
        let display = json_str(self.st.topic("display"), "current");
        children.push(self.tool(CLIPBOARD, PH_CLIPBOARD, Msg::Toggle("clipboard"), "Portapapeles".into()));
        children.push(self.tool(
            DISPLAY,
            PH_DISPLAY,
            Msg::Toggle("display"),
            format!("Pantalla: {display}"),
        ));
        children.push(self.tool(WALLPAPERS, PH_WALLPAPERS, Msg::Toggle("wallpapers"), "Wallpapers".into()));
        children.push(self.tool(
            PICKER,
            PH_PICKER,
            Msg::Spawn(PICKER_CMD.into()),
            "Selector de color".into(),
        ));
        if self.vertical {
            // Volume, network, battery and notifications in one capsule a
            // shade lighter than the block, instead of a divider above them.
            children.push(self.indicators().with(|s| {
                s.background = Some(fg().transparentize(0.93));
                s.margin = gtrbl(0.3 * EM, 0.25 * EM, 0.25 * EM, 0.25 * EM);
            }));
        } else {
            children.push(divider(self.vertical));
            children.push(self.indicators());
        }
        if self.vertical {
            // Design 2: tools sit flat on the panel, only the indicators'
            // capsule is highlighted.
            return group(Direction::Column, children).with(|s| {
                s.background = None;
                s.shadows.clear();
            });
        }
        group(Direction::Row, children)
    }

    fn power(&self) -> Element<Msg> {
        let pad = if self.vertical {
            gall(0.4 * V_ICON)
        } else {
            gvh(0.0, 0.7 * H_ICON)
        };
        let child = if self.vertical { ph(PH_POWER, self.icon_size()) } else { label(POWER, self.icon_size()) }
            .with(|s| s.padding = pad);
        keep_color(
            button(
                child,
                true,
                theme::PANEL_BUTTON_RADIUS,
                Some(Msg::Toggle("powermenu")),
            ),
            red(),
        )
    }
}

fn bin(e: Element<Msg>, margin: Edges) -> Element<Msg> {
    e.with(|s| s.margin = margin)
}

// ---------------------------------------------------------------- vertical

fn v_clock(st: &State) -> Element<Msg> {
    let clock = st.topic("sys").get("clock").unwrap_or(&Value::Null);
    let f = 1.4 * EM;
    let sep = separator(2, 0.15 * EM, fg()).with(|s| {
        s.min_height = Some(px(0.2 * EM));
        s.padding = gvh(0.0, 0.3 * EM);
    });
    let inner = column(vec![
        label(json_str(clock, "hour"), f),
        sep,
        label(json_str(clock, "minutes"), f),
    ])
    .with(|s| s.padding = gall(0.4 * EM));
    // `&.clock { @include button($flat: false) }`: default $radii.
    button(inner, false, theme::RADII, Some(Msg::Toggle("calendar")))
}

fn v_media(st: &State) -> Option<Element<Msg>> {
    let media = st.topic("media");
    if json_list(media, "players").is_empty() {
        return None;
    }
    let p = media.get("preferred").unwrap_or(&Value::Null);
    let name = json_str(p, "name");
    let r = theme::PANEL_BUTTON_RADIUS;
    let bin_margin = gvh(0.2 * EM, 0.4 * EM);
    let mut out = Vec::with_capacity(2);
    if !name.is_empty() {
        // `.media .controls button { .icon }`: the button is 1.3em and its
        // label another 1.3em of that.
        let ctl = |glyph: &str, enabled: bool, action: &str| {
            let mut b = row(vec![label(glyph, V_ICON * 1.3).expand(true)])
                .with(|s| s.color = Some(fg().transparentize(0.3)))
                .hover(crate::ui::Style {
                    color: Some(fg().transparentize(0.15)),
                    ..crate::ui::Style::new()
                })
                .pressed(crate::ui::Style {
                    color: Some(fg()),
                    ..crate::ui::Style::new()
                });
            if enabled {
                b = b.on_click(run(&["player", name, action]));
            }
            b
        };
        let status = json_str(p, "status");
        let (normal, hover, _) = theme::button(false, r);
        let controls = column(vec![
            ctl(PREV, json_bool(p, "canPrev"), "prev"),
            ctl(
                if status == "Playing" { PAUSE } else { PLAY },
                json_bool(p, "canPlay"),
                "play-pause",
            ),
            ctl(NEXT, json_bool(p, "canNext"), "next"),
        ])
        .style(normal)
        .hover(hover);
        out.push(bin(controls, bin_margin));
    }
    let owned = name.to_owned();
    let icon = label(json_str(p, "icon"), V_ICON).with(|s| s.color = player_color(name));
    let player = button(icon, true, r, Some(Msg::Toggle("media")))
        .with(|s| s.min_height = Some(px(2.6 * EM)))
        .on_scroll(move |d| Msg::Run(vec!["player".into(), owned.clone(), scroll_word(d)]));
    out.push(bin(player, bin_margin));
    Some(column(out))
}

/// `bar` (vbar.yuck): window bar_left.
pub fn vertical(st: &State) -> Element<Msg> {
    let b = Bar { st, vertical: true };
    let top_m = gtrbl(0.4 * EM, 0.4 * EM, 0.0, 0.4 * EM);
    let mid_m = gvh(0.2 * EM, 0.4 * EM);
    let bot_m = gtrbl(0.0, 0.4 * EM, 0.4 * EM, 0.4 * EM);

    let mut left = vec![bin(b.nav(), top_m)];
    if let Some(m) = b.mode() {
        left.push(bin(m, top_m));
    }
    let mut center = vec![bin(v_clock(st), mid_m)];
    if let Some(media) = v_media(st) {
        center.push(separator(3, 0.3 * EM, fg().transparentize(0.6)).with(|s| {
            s.margin = gvh(0.3 * EM, 0.0);
            s.padding = gvh(0.0, 0.8 * EM);
        }));
        center.push(media);
    }
    let mut right = vec![bin(b.system(), bot_m), bin(b.power(), bot_m)];
    if let Some(tray) = super::tray::bar(st, true) {
        right.insert(0, bin(tray, bot_m));
    }

    center_box(
        Direction::Column,
        Some(column(left).valign(Align::Start)),
        Some(column(center)),
        Some(column(right).valign(Align::End)),
    )
    .with(|s| {
        s.min_width = Some(px(2.2 * EM));
        s.font_weight = Some(FontWeight::Bold);
        s.color = Some(fg());
        s.background = Some(bg());
        s.radius = Radius::all(theme::PANEL_RADIUS);
        s.border_width = theme::BORDER_WIDTH;
        s.border_color = Some(theme::popover_border_color());
        s.shadows = vec![Shadow {
            x: 0.0,
            y: 0.0,
            blur: 5.0,
            spread: 0.0,
            color: Color::rgba(0, 0, 0, 77),
            inset: false,
        }];
        s.margin = theme::vbar_margin();
    })
}

// ---------------------------------------------------------------- horizontal

fn h_clock(st: &State) -> Element<Msg> {
    let clock = st.topic("sys").get("clock").unwrap_or(&Value::Null);
    let child = text(json_str(clock, "panel")).with(|s| s.padding = gvh(0.0, 0.7 * H_FONT));
    button(
        child,
        true,
        theme::PANEL_BUTTON_RADIUS,
        Some(Msg::Toggle("calendar")),
    )
}

fn h_media(st: &State) -> Option<Element<Msg>> {
    let p = st.topic("media").get("preferred").unwrap_or(&Value::Null);
    let name = json_str(p, "name");
    if name.is_empty() {
        return None;
    }
    let inner = row(vec![
        label(json_str(p, "icon"), H_ICON).with(|s| {
            s.color = player_color(name);
            s.margin = gtrbl(0.0, 0.2 * H_ICON, 0.0, 0.0);
        }),
        text(format!(
            "{} - {}",
            json_str(p, "artist"),
            json_str(p, "title")
        )),
    ])
    .with(|s| s.padding = gvh(0.0, 0.7 * H_FONT));
    let owned = name.to_owned();
    Some(
        button(
            inner,
            true,
            theme::PANEL_BUTTON_RADIUS,
            Some(run(&["player", name, "play-pause"])),
        )
        .on_scroll(move |d| Msg::Run(vec!["player".into(), owned.clone(), scroll_word(d)])),
    )
}

/// `hbar` (hbar.yuck): window bar_top.
pub fn horizontal(st: &State) -> Element<Msg> {
    let b = Bar {
        st,
        vertical: false,
    };
    let m = gvh(3.0, 2.0);
    let mut left = vec![bin(b.nav(), m), bin(h_clock(st), m)];
    if let Some(mode) = b.mode() {
        left.push(bin(mode, m));
    }
    let center = h_media(st)
        .map(|e| bin(e, m))
        .unwrap_or_else(|| row(vec![]));
    let mut right = vec![
        bin(b.system(), m),
        bin(b.power(), gtrbl(3.0, 4.0, 3.0, 2.0)),
    ];
    if let Some(tray) = super::tray::bar(st, false) {
        right.insert(0, bin(tray, m));
    }
    let right = row(right).halign(Align::End);

    let panel = center_box(Direction::Row, Some(row(left)), Some(center), Some(right))
        .with(|s| s.min_height = Some(px(2.2 * H_PANEL_FONT)))
        .expand(true);
    // border-bottom: $border_width solid $popover_border_color
    let border = row(vec![]).with(|s| {
        s.min_height = Some(theme::BORDER_WIDTH);
        s.background = Some(theme::popover_border_color());
    });
    column(vec![panel, border]).with(|s| {
        s.font_weight = Some(FontWeight::Bold);
        s.color = Some(fg());
        s.background = Some(bg());
    })
}
