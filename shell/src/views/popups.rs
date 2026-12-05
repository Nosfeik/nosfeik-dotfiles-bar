//! Calendar, media, quicksettings (notification center) and power menu:
//! eww/yuck/windows/{datemenu,media,noti_center,powermenu}.yuck.
//!
//! Sizes, colors and radii come from Aylur's SCSS (eww/scss/windows/*.scss
//! and widgets/*.scss); `em` values are relative to the 14 px base font.

use chrono::{Datelike, Duration, Local, NaiveDate};
use serde_json::Value;

use super::{BarPos, Msg, State};
use crate::theme::{self, *};
use crate::ui::{self, Align, Color, Direction, Edges, Element, Radius, Shadow, Style};

const EM: f32 = FONT_SIZE;

// Nerd Font glyphs, copied from the yuck sources (escaped so they survive editing).
const ICON_SHUFFLE: &str = "\u{F049F}";
const ICON_PREV: &str = "\u{F04AE}";
const ICON_PAUSE: &str = "\u{F03E6}";
const ICON_PLAY: &str = "\u{F040D}";
const ICON_NEXT: &str = "\u{F04AD}";
const ICON_LOOP: &str = "\u{F0453}";
const ICON_CPU: &str = "\u{F061A}";
const ICON_RAM: &str = "\u{F035B}";
const ICON_DISK: &str = "\u{F02CA}";
// GTK calendar arrows (pan-start/pan-end-symbolic): fa-angle-left/right.
const ICON_ARROW_LEFT: &str = "\u{F104}";
const ICON_ARROW_RIGHT: &str = "\u{F105}";

// ---------------------------------------------------------------- helpers

fn vstr<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn vnum(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

fn run(args: &[&str]) -> Msg {
    Msg::Run(args.iter().map(|s| (*s).to_owned()).collect())
}

fn label(t: impl Into<String>, size: f32) -> Element<Msg> {
    ui::text(t).with(|s| s.font_size = Some(size))
}

fn inset(color: Color, spread: f32) -> Shadow {
    Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread,
        color,
        inset: true,
    }
}

/// `text-shadow: none` under an ancestor that sets one.
fn no_text_shadow() -> Shadow {
    Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: 0.0,
        color: Color::TRANSPARENT,
        inset: false,
    }
}

/// A GTK button: a bin whose child takes the whole allocation.
fn gtk_button(
    child: Element<Msg>,
    msg: Option<Msg>,
    (normal, hover, active): (Style, Style, Style),
) -> Element<Msg> {
    let b = ui::row(vec![child.expand(true)])
        .style(normal)
        .hover(hover)
        .pressed(active);
    match msg {
        Some(m) => b.on_click(m),
        None => b,
    }
}

/// eww/yuck/widgets/popup.yuck: a spacer the size of the bar, then the
/// panel at the start or the end of the remaining space. Only the panel is
/// content; a click anywhere else closes the window (engine).
fn popup_layout(st: &State, end: bool, valign: Align, panel: Element<Msg>) -> Element<Msg> {
    let pad = match st.pos {
        BarPos::Left => Edges::trbl(0.0, 0.0, 0.0, POPUP_SPACER_LEFT),
        BarPos::Top => Edges::trbl(POPUP_SPACER_TOP, 0.0, 0.0, 0.0),
    };
    let halign = if end { Align::End } else { Align::Start };
    ui::row(vec![panel.expand(true).halign(halign).valign(valign)]).with(|s| s.padding = pad)
}

// ---------------------------------------------------------------- calendar

/// datemenu.yuck: clock, uptime, month grid and the cpu/ram/disk rings.
pub fn calendar(st: &State) -> Element<Msg> {
    let sys = st.topic("sys");
    let clock = &sys["clock"];
    let shadow = Some(theme::text_shadow());

    // `.clock *`: every label gets the margin and the 7em size.
    // GTK uses the font's line height (~1.17 for Ubuntu), not 1.2.
    let big = |t: &str| {
        label(t, 7.0 * EM).with(|s| {
            s.margin.top = SPACING;
            s.height = Some(114.0);
        })
    };
    let clock_row = ui::row(vec![
        big(vstr(clock, "hour")),
        big(":"),
        big(vstr(clock, "minutes")),
    ])
    .halign(Align::Center)
    .with(|s| s.text_shadow = shadow);

    let uptime = label(format!("uptime: {}", vstr(sys, "uptime")), 1.1 * EM).with(|s| {
        s.margin.bottom = SPACING * 2.0;
        s.color = Some(fg().transparentize(0.3));
        s.text_shadow = shadow;
    });

    let bin = ui::column(vec![month_grid(st)])
        .style(widget(WIDGET_RADIUS))
        .with(|s| {
            s.margin = Edges::all(SPACING);
            s.padding = Edges::trbl(EM, 2.0 * EM, 0.4 * EM, 2.0 * EM);
        });

    let mut rings = vec![
        sysprogress(
            vnum(sys, "cpu"),
            ICON_CPU,
            format!("CPU {}%", vnum(sys, "cpu")),
        ),
        sysprogress(
            vnum(sys, "ram"),
            ICON_RAM,
            format!(
                "RAM {}% ({} / {})",
                vnum(sys, "ram"),
                vstr(sys, "ram_used"),
                vstr(sys, "ram_total")
            ),
        ),
        sysprogress(
            vnum(sys, "disk"),
            ICON_DISK,
            format!(
                "Disk {}% ({} / {})",
                vnum(sys, "disk"),
                vstr(sys, "disk_used"),
                vstr(sys, "disk_total")
            ),
        ),
    ];
    if let Some(battery) = super::battery::Battery::from_sys(sys) {
        rings.push(sysprogress_color(
            battery.percent,
            battery.icon(),
            battery.tooltip(),
            battery.ring_color(),
        ));
    }
    let system = ui::row(rings).homogeneous(true);

    let panel = ui::column(vec![clock_row, uptime, bin, system, super::weather::card(st)])
        .style(floating_widget(true, POPOVER_PADDING));
    let valign = if st.pos == BarPos::Top {
        Align::Start
    } else {
        Align::Center
    };
    popup_layout(st, false, valign, panel)
}

/// sysprogress.yuck: eww's circular-progress (`:start-at 75 :clockwise
/// false`, background-color = trough, color = arc) in a widget box.
fn sysprogress(percent: f64, icon: &str, tip: String) -> Element<Msg> {
    sysprogress_color(percent, icon, tip, accent())
}

fn sysprogress_color(percent: f64, icon: &str, tip: String, color: Color) -> Element<Msg> {
    let v = (percent / 100.0).clamp(0.0, 1.0) as f32;
    // The engine draws arcs clockwise from 12 o'clock. A counter-clockwise
    // arc of `v` is a full accent ring with a clockwise trough arc of `1 - v`
    // drawn over it; the trough arc is painted three times so the accent
    // ring below does not show through its antialiased edges.
    let trough =
        |icon: Option<Element<Msg>>| ui::ring(1.0 - v, 7.0, Color::TRANSPARENT, bg(), icon);
    let ring = ui::overlay(vec![
        ui::ring(0.0, 7.0, color, Color::TRANSPARENT, None),
        trough(None),
        trough(None),
        trough(Some(label(icon, 1.3 * EM))),
    ])
    .with(|s| s.color = Some(color))
    .expand(true);
    ui::row(vec![ring])
        .style(widget(WIDGET_RADIUS))
        .tooltip(tip)
        .with(|s| {
            s.margin = Edges::all(SPACING);
            s.padding = Edges::all(5.0);
            s.min_width = Some(3.4 * EM);
            s.min_height = Some(3.4 * EM);
        })
}

const CELL_W: f32 = 43.0;
const CELL_H: f32 = 28.0;

/// GTK's calendar widget styled by widgets/calendar.scss: header with
/// month/year arrows, day names, six weeks starting on Sunday, the selected
/// day (today, or the same day number in another month) boxed.
fn month_grid(st: &State) -> Element<Msg> {
    let today = Local::now().date_naive();
    let off = st.ui("calendar_month");
    let total = today.year() as i64 * 12 + today.month0() as i64 + off;
    let (year, month0) = (total.div_euclid(12) as i32, total.rem_euclid(12) as u32);
    let first = NaiveDate::from_ymd_opt(year, month0 + 1, 1).unwrap_or(today);
    let next = if month0 == 11 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month0 + 2, 1)
    };
    let days_in_month = next.map_or(31, |n| (n - first).num_days() as u32);
    let selected = today.day().min(days_in_month);
    let font = 1.2 * EM;
    let dim = fg().transparentize(0.5);

    let arrow = |glyph: &str, delta: i64| {
        let (n, h, a) = theme::button(true, BUTTON_RADIUS);
        gtk_button(
            label(glyph, EM),
            Some(Msg::SetUi("calendar_month", off + delta)),
            (n, h, a),
        )
        .valign(Align::Center)
        .with(|s| s.padding = Edges::vh(2.0, 5.0))
    };
    let month_name = chrono::Month::try_from(month0 as u8 + 1).map_or("", |m| m.name());
    let header = ui::row(vec![
        arrow(ICON_ARROW_LEFT, -1),
        label(month_name, font).with(|s| s.color = Some(dim)),
        arrow(ICON_ARROW_RIGHT, 1),
        ui::spacer(),
        arrow(ICON_ARROW_LEFT, -12),
        label(year.to_string(), font).with(|s| s.color = Some(dim)),
        arrow(ICON_ARROW_RIGHT, 12),
    ])
    .with(|s| {
        s.height = Some(26.0);
        s.padding = Edges::vh(0.0, 3.0);
    });

    let cell = |t: String, color: Color| {
        label(t, font).with(|s| {
            s.color = Some(color);
            s.width = Some(CELL_W);
            s.height = Some(CELL_H);
        })
    };

    let mut rows = Vec::with_capacity(8);
    rows.push(header);
    let names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let day_names = names
        .iter()
        .map(|n| {
            cell((*n).to_owned(), accent().transparentize(0.5)).with(|s| s.height = Some(20.0))
        })
        .collect();
    rows.push(
        ui::row(day_names)
            .halign(Align::Center)
            .with(|s| s.margin.top = 10.0),
    );

    let start = first - Duration::days(first.weekday().num_days_from_sunday() as i64);
    for week in 0..6 {
        let mut cells = Vec::with_capacity(7);
        for d in 0..7 {
            let date = start + Duration::days(week * 7 + d);
            let in_month = date.month0() == month0;
            let color = if in_month {
                fg()
            } else {
                fg().transparentize(0.9)
            };
            let mut c = cell(date.day().to_string(), color);
            if in_month && date.day() == selected {
                c = c.with(|s| {
                    s.width = Some(CELL_W - 1.0);
                    s.margin = Edges::vh(0.0, 0.5);
                    s.radius = Radius::all(BUTTON_RADIUS);
                    s.shadows = vec![
                        Shadow {
                            x: 0.0,
                            y: -8.0,
                            blur: 0.0,
                            spread: 0.0,
                            color: accent().transparentize(0.5),
                            inset: true,
                        },
                        inset(accent(), 1.0),
                    ];
                });
            }
            cells.push(c);
        }
        rows.push(ui::row(cells).halign(Align::Center));
    }

    // `calendar { padding: .2em }`; GTK leaves some extra room below the grid.
    ui::column(rows).with(|s| {
        s.padding = Edges::trbl(0.2 * font, 0.2 * font, 0.2 * font + 12.0, 0.2 * font);
        s.min_width = Some(7.0 * CELL_W + 6.0);
    })
}

// ---------------------------------------------------------------- media

/// media.yuck: one popover per player.
pub fn media(st: &State) -> Element<Msg> {
    let media = st.topic("media");
    let positions = st.topic("media_positions");
    let players = match media["players"].as_array() {
        Some(list) => list
            .iter()
            .map(|p| player(p, &positions[vstr(p, "name")]).halign(Align::Start))
            .collect(),
        None => Vec::new(),
    };
    let top = st.pos == BarPos::Top;
    let valign = if top { Align::Start } else { Align::Center };
    popup_layout(st, top, valign, ui::column(players))
}

/// widgets/media.yuck `media_player` with `@include media($height: 20em,
/// $style: 'popover')`.
fn player(p: &Value, pos: &Value) -> Element<Msg> {
    let name = vstr(p, "name");
    let (accent, icon_color) = match name {
        "spotify" => (green(), green()),
        "mpv" => (magenta(), magenta()),
        "firefox" => (accent(), orange()),
        _ => (accent(), fg()),
    };
    let length = vnum(p, "length");
    let has_length = length > 0.0;
    let position = pos["position"].as_f64().unwrap_or(0.0);
    let cmd = |c: &str| run(&["player", name, c]);

    // top: artist / title
    let line = |t: &str, size: f32, color: Color| {
        ui::text_with(t, ui::Ellipsize::None, false, Some(42))
            .halign(Align::Start)
            .with(|s| {
                s.font_size = Some(size);
                s.color = Some(color);
            })
    };
    let info = ui::column(vec![
        line(vstr(p, "artist"), 1.2 * EM, fg()),
        line(vstr(p, "title"), EM, fg().transparentize(0.2)),
    ])
    .valign(Align::Start)
    .with(|s| s.margin = Edges::all(SPACING));

    // bottom: position slider, player icon + time, controls
    let owned = name.to_owned();
    let seek = ui::slider(
        if has_length {
            (position / length) as f32
        } else {
            0.0
        },
        Direction::Row,
        button_bg(),
        fg().transparentize(0.3),
        0.4 * EM,
        move |v| {
            Msg::Run(vec![
                "player".into(),
                owned.clone(),
                "position".into(),
                format!("{:.0}", v as f64 * length),
            ])
        },
    )
    .visible(has_length);

    let pos_str = pos["positionStr"].as_str().unwrap_or("0:00");
    let left = ui::row(vec![
        label(vstr(p, "icon"), 1.4 * EM).with(|s| {
            s.margin.left = 0.6 * 1.4 * EM;
            s.color = Some(icon_color);
        }),
        label(format!("{pos_str} / {}", vstr(p, "lengthStr")), EM)
            .halign(Align::Start)
            .visible(has_length)
            .with(|s| {
                s.margin = Edges::all(SPACING);
                s.color = Some(fg().transparentize(0.2));
            }),
    ]);

    let normal = fg().transparentize(0.3);
    let inactive = fg().transparentize(0.7);
    // (glyph, size, color, hover changes color, clickable, command)
    let ctl = |glyph: &str, size: f32, color: Color, hover: bool, enabled: bool, c: &str| {
        let mut b = ui::row(vec![label(glyph, size).expand(true)]).with(|s| {
            s.color = Some(color);
            if !enabled {
                s.text_shadow = Some(no_text_shadow());
            }
        });
        if hover {
            b = b.hover(Style {
                color: Some(fg()),
                ..Style::new()
            });
        }
        if enabled {
            b = b.on_click(cmd(c));
        }
        b
    };
    let mut buttons = Vec::with_capacity(5);
    if let Some(shuffle) = p["shuffle"].as_bool() {
        let color = if shuffle { accent } else { normal };
        buttons.push(ctl(
            ICON_SHUFFLE,
            1.2 * EM,
            color,
            !shuffle,
            true,
            "shuffle",
        ));
    }
    let can_prev = p["canPrev"].as_bool().unwrap_or(false);
    let can_next = p["canNext"].as_bool().unwrap_or(false);
    let can_play = p["canPlay"].as_bool().unwrap_or(false);
    let playing = vstr(p, "status") == "Playing";
    buttons.push(ctl(
        ICON_PREV,
        2.0 * EM,
        if can_prev { normal } else { inactive },
        can_prev,
        can_prev,
        "prev",
    ));
    buttons.push(ctl(
        if playing { ICON_PAUSE } else { ICON_PLAY },
        2.0 * EM,
        normal,
        true,
        can_play,
        "play-pause",
    ));
    buttons.push(ctl(
        ICON_NEXT,
        2.0 * EM,
        if can_next { normal } else { inactive },
        can_next,
        can_next,
        "next",
    ));
    if let Some(mode) = p["loop"].as_str() {
        let color = match mode {
            "Playlist" => accent.transparentize(0.2),
            "Track" => accent,
            _ => normal,
        };
        buttons.push(ctl(
            ICON_LOOP,
            1.2 * EM,
            color,
            mode == "None",
            true,
            "loop",
        ));
    }
    let controls = ui::row(buttons)
        .halign(Align::End)
        .expand(true)
        .with(|s| s.margin = Edges::all(SPACING));

    let bottom = ui::column(vec![seek, ui::row(vec![left, controls])]).valign(Align::End);

    // `.darkened`: inset 0 0 3em 1em transparentize($bg_color, 0.1)
    let darkened = ui::column(vec![info, bottom]).homogeneous(true).with(|s| {
        s.radius = Radius::all(RADII * 0.99);
        if theme::is_light() {
            // eww common.scss @mixin darkened, light branch.
            s.background = Some(bg().transparentize(0.5));
        } else {
            s.shadows = vec![Shadow {
                x: 0.0,
                y: 0.0,
                blur: 3.0 * EM,
                spread: EM,
                color: bg().transparentize(0.1),
                inset: true,
            }];
        }
    });

    let cover_path = vstr(p, "cover");
    let mut layers = Vec::with_capacity(2);
    if !cover_path.is_empty() {
        // background-size: cover; sized by the overlay, not by the image.
        layers.push(ui::image(cover_path, true).with(|s| {
            s.width = Some(0.0);
            s.height = Some(0.0);
            s.radius = Radius::all(RADII);
        }));
    }
    layers.push(darkened);
    let cover = ui::overlay(layers).expand(true).with(|s| {
        s.radius = Radius::all(RADII);
        s.min_width = Some(20.0 * EM);
    });

    let volume = vnum(p, "volume");
    let owned = name.to_owned();
    let sidebar = ui::column(vec![ui::slider(
        (volume / 100.0).clamp(0.0, 1.0) as f32,
        Direction::Column,
        button_bg(),
        accent,
        0.6 * EM,
        move |v| {
            Msg::Run(vec![
                "player".into(),
                owned.clone(),
                "volume".into(),
                format!("{:.0}", v * 100.0),
            ])
        },
    )
    .expand(true)])
    .visible(volume >= 0.0)
    .with(|s| s.margin = Edges::all(SPACING * 2.0));

    ui::row(vec![cover, sidebar])
        .style(floating_widget(true, 0.0))
        .with(|s| {
            s.radius = Radius::all(RADII);
            s.margin = Edges::all(SPACING);
            s.min_height = Some(20.0 * EM);
            s.text_shadow = Some(theme::text_shadow());
        })
}

// ---------------------------------------------------------------- quicksettings

/// Large quick controls above the notification center.
pub fn quicksettings(st: &State) -> Element<Msg> {
    let panel = super::qsnoti::panel(st);
    popup_layout(st, st.pos == BarPos::Top, Align::Fill, panel)
}

// ---------------------------------------------------------------- powermenu

const POWER: [(&str, &str, &str); 5] = [
    ("sleep 0.3; i3lock -c 171717", "lock", "Lock Screen"),
    ("systemctl suspend", "suspend", "Suspend"),
    ("systemctl reboot", "reboot", "Restart"),
    ("i3-msg exit", "logout", "Log Out"),
    ("systemctl poweroff", "shutdown", "Shutdown"),
];

/// powermenu.yuck: dimmed full-screen dialog with five buttons.
pub fn powermenu(st: &State) -> Element<Msg> {
    let _ = st;
    let dir = super::assets_dir().join("powermenu");
    let bins = POWER
        .iter()
        .enumerate()
        .map(|(i, (action, icon, text))| {
            // GTK focuses the first button: `@include button($focusable: true)`.
            let (mut n, h, a) = theme::button(false, RADII * 2.4);
            if i == 0 {
                n.background = Some(theme::hover());
                n.color = Some(hover_fg());
                n.shadows = vec![inset(accent(), BORDER_WIDTH)];
            }
            let icon = ui::image(
                dir.join(format!(
                    "{}{icon}.png",
                    if theme::is_light() { "light-" } else { "" }
                )),
                false,
            )
            .halign(Align::Center)
            .with(|s| {
                s.width = Some(130.0 - 48.0);
                s.height = Some(130.0 - 48.0);
                s.margin = Edges::all(24.0);
            });
            // Close first so i3lock can grab the screen (eww ran
            // `bar-daemon toggle powermenu; <action>`).
            let msg = Msg::Many(vec![
                Msg::Close("powermenu"),
                Msg::Spawn(action.to_string()),
            ]);
            let button = gtk_button(icon, Some(msg), (n, h, a)).with(|s| {
                s.min_width = Some(130.0);
                s.min_height = Some(130.0);
            });
            ui::column(vec![
                button,
                label(*text, 20.0).with(|s| s.margin = Edges::vh(8.0, 0.0)),
            ])
            .tooltip(*text)
            .with(|s| s.margin = Edges::trbl(15.0, 15.0, 0.0, 15.0))
        })
        .collect();
    let menu = ui::row(bins).with(|s| {
        s.padding = Edges::all(15.0);
        s.radius = Radius::all(RADII * 3.0);
    });
    // Clicks on the panel itself do nothing (only the dim background closes).
    let content = ui::column(vec![menu])
        .style(floating_widget(true, POPOVER_PADDING))
        .halign(Align::Center)
        .valign(Align::Center)
        .expand(true)
        .on_click(Msg::SetUi("powermenu_panel", 0));
    ui::row(vec![content])
        // rgba(0,0,0,.5) twice: eww gives both the window and the root
        // eventbox the `background` class (measured ~75 % in the captures).
        .with(|s| s.background = Some(Color::rgba(0, 0, 0, 191)))
        .on_click(Msg::Toggle("powermenu"))
}
