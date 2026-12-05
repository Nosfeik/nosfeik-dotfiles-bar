//! Launcher and tool menus, matching the eww yuck and i3.scss overrides.
use super::{BarPos, Msg, State};
use crate::theme as t;
use crate::ui::{self, Align, Color, Edges, Element, Ellipsize, Font, FontWeight, Radius, Shadow};
use serde_json::Value;

fn string<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn flag(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}
fn items(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn run(words: &[&str]) -> Msg {
    Msg::Run(words.iter().map(|s| (*s).into()).collect())
}
fn indexed(topic: &str, action: &str, v: &Value, key: &str) -> Msg {
    Msg::Run(vec![
        topic.into(),
        action.into(),
        v[key].as_i64().unwrap_or(0).to_string(),
    ])
}
fn label(s: impl Into<String>) -> Element<Msg> {
    ui::text(s).halign(Align::Start)
}
fn muted(s: impl Into<String>, size: f32) -> Element<Msg> {
    label(s).with(|s| {
        s.font_size = Some(size);
        s.color = Some(t::fg().alpha(0.6));
    })
}
fn glyph(s: &str, size: f32, color: Color) -> Element<Msg> {
    ui::text(s).with(|s| {
        s.font_size = Some(size);
        s.color = Some(color);
    })
}
fn button(child: Element<Msg>, msg: Msg, flat: bool) -> Element<Msg> {
    let (normal, hover, pressed) = t::button(flat, t::BUTTON_RADIUS);
    ui::row(vec![child.expand(true)])
        .style(normal)
        .hover(hover)
        .pressed(pressed)
        .on_click(msg)
}
/// Keyboard selection: the same look as the pointer over the button.
fn selected(el: Element<Msg>, on: bool) -> Element<Msg> {
    if !on {
        return el;
    }
    let hover = t::button(true, t::BUTTON_RADIUS).1;
    el.with(|s| {
        s.background = hover.background;
        s.color = hover.color;
        s.shadows = hover.shadows;
    })
}
/// Rows from the list's `top` on, with the selected one marked. Wheel
/// scrolling goes through the app so the keyboard can follow it.
fn nav_rows<'a>(
    st: &'a State,
    list: super::NavList,
) -> impl Iterator<Item = (bool, &'a Value)> + 'a {
    let (sel, top) = if list == super::WALLPAPER_GRID {
        let (row, _, top) = super::wallpaper_cursor(st);
        (row, top)
    } else {
        list.window_of(st)
    };
    list.rows(st)
        .iter()
        .enumerate()
        .skip(top)
        .map(move |(i, v)| (i == sel, v))
}
fn nav_scroll(list: super::NavList, rows: Vec<Element<Msg>>) -> Element<Msg> {
    let window = list.window;
    ui::scroll(format!("{window}_list"), ui::column(rows))
        .on_scroll(move |d| Msg::ScrollList(window, if d == ui::ScrollDir::Up { -1 } else { 1 }))
}

/// Launcher rows have a fixed height so the view knows how many fit.
const LAUNCHER_ROW_H: f32 = 52.0;
/// Separator line (1px + 2px margins) + row.
const LAUNCHER_PITCH: f32 = LAUNCHER_ROW_H + 5.0;
/// Panel height minus padding, search box and its margin.
const LAUNCHER_LIST_H: f32 = 614.0 - 2.0 * 42.0 - 89.0 - 42.0;
pub const LAUNCHER_VISIBLE: usize = (LAUNCHER_LIST_H / LAUNCHER_PITCH) as usize;
const CLIPBOARD_ROW_H: f32 = 57.0;
const CLIPBOARD_PITCH: f32 = CLIPBOARD_ROW_H + 4.0;
const CLIPBOARD_LIST_H: f32 = 364.0;
pub const CLIPBOARD_VISIBLE: usize = (CLIPBOARD_LIST_H / CLIPBOARD_PITCH) as usize;
const WALLPAPER_THUMB_H: f32 = 108.0;
/// Thumbnail + 4px padding and 4px margin on each side.
const WALLPAPER_PITCH: f32 = WALLPAPER_THUMB_H + 16.0;
const WALLPAPER_LIST_H: f32 = 372.0;
pub const WALLPAPER_VISIBLE: usize = (WALLPAPER_LIST_H / WALLPAPER_PITCH) as usize;

fn outline(el: Element<Msg>, active: bool, width: f32) -> Element<Msg> {
    if !active {
        return el;
    }
    el.with(|s| {
        s.shadows.push(Shadow {
            x: 0.0,
            y: 0.0,
            blur: 0.0,
            spread: width,
            color: t::accent(),
            inset: true,
        })
    })
}
fn panel(children: Vec<Element<Msg>>, width: f32, padding: f32) -> Element<Msg> {
    ui::column(children)
        .style(t::floating_widget(true, padding))
        .with(|s| {
            s.width = Some(width);
            s.font_size = Some(t::FONT_SIZE);
        })
        .halign(Align::Start)
        .valign(Align::Start)
}
fn dialog(name: &'static str, panel: Element<Msg>) -> Element<Msg> {
    ui::overlay(vec![
        ui::spacer().on_click(Msg::Toggle(name)),
        panel.halign(Align::Center).valign(Align::Center),
    ])
}
fn popup(st: &State, panel: Element<Msg>) -> Element<Msg> {
    // popup_layout.yuck deliberately reserves 69px, even though i3's gap is 53px.
    let top = st.pos == BarPos::Top;
    ui::overlay(vec![panel
        .halign(if top { Align::End } else { Align::Start })
        .valign(if top { Align::Start } else { Align::End })])
    .with(|s| {
        s.padding = if top {
            Edges::trbl(35.0, 0.0, 0.0, 0.0)
        } else {
            Edges::trbl(0.0, 0.0, 0.0, 69.0)
        };
    })
}
/// `popup` placement for a focused dialog: the window covers the monitor, so
/// a click anywhere outside the panel (bar strip included) closes it.
fn popup_dialog(st: &State, name: &'static str, panel: Element<Msg>) -> Element<Msg> {
    let top = st.pos == BarPos::Top;
    ui::overlay(vec![
        ui::spacer().on_click(Msg::Close(name)),
        panel
            .halign(if top { Align::End } else { Align::Start })
            .valign(if top { Align::Start } else { Align::End })
            .with(|s| {
                if top {
                    s.margin.top += 35.0;
                } else {
                    s.margin.left += 69.0;
                }
            }),
    ])
}
fn header(icon: &str, title: &str, trailing: Option<Element<Msg>>) -> Element<Msg> {
    let mut children = vec![
        glyph(icon, 21.0, t::accent()).with(|s| s.margin.right = 8.4),
        label(title).with(|s| s.font_size = Some(19.6)),
    ];
    if let Some(end) = trailing {
        children.push(ui::spacer());
        children.push(end);
    }
    ui::row(children).with(|s| s.margin.bottom = 8.0)
}
fn search(key: &'static str, value: &str, launcher: bool) -> Element<Msg> {
    let icon = glyph("", 14.0, t::fg()).valign(Align::Fill).style({
        let mut s = t::button(false, t::RADII).0;
        s.min_width = Some(33.6);
        s.margin.right = 8.0;
        s
    });
    let input = ui::input(
        key,
        value,
        "",
        move |s| Msg::Input(key, s),
        Some(Msg::Submit(key)),
    )
    .style(t::button(false, t::RADII).0)
    .with(|s| {
        s.padding = Edges::vh(8.4, 11.2);
    })
    .expand(true);
    let mut row = ui::row(vec![icon, input]);
    if launcher {
        if let ui::Kind::Box { children, .. } = &mut row.kind {
            for child in children {
                child.style.background = Some(t::bg().alpha(0.9));
                child.style.shadows = vec![Shadow {
                    x: 0.0,
                    y: 0.0,
                    blur: 5.0,
                    spread: 0.0,
                    color: Color::rgba(0, 0, 0, 102),
                    inset: false,
                }];
            }
        }
    }
    row
}

pub fn app_launcher(st: &State) -> Element<Msg> {
    let fallback = super::assets_dir().join("wallpaper.png");
    let background = match string(st.topic("wallpaper_background"), "path") {
        "" => fallback.as_path(),
        p => std::path::Path::new(p),
    };
    let search = ui::overlay(vec![
        // SCSS: background-size: cover; background-position: right bottom
        ui::image(background, true).with(|s| {
            s.radius = Radius::all(t::RADII);
            s.image_position = Some((1.0, 1.0));
        }),
        search("launcher", &st.launcher_query, true).with(|s| s.margin = Edges::all(28.0)),
    ])
    .with(|s| {
        s.height = Some(89.0);
        s.margin.bottom = 42.0;
    });
    let apps = nav_rows(st, super::LAUNCHER_LIST)
        .map(|(is_selected, app)| {
            let mut texts = vec![label(string(app, "name")).with(|s| s.font_size = Some(15.4))];
            let description = string(app, "description");
            if !description.is_empty() && description != "null" {
                texts.push(
                    ui::text_with(description, Ellipsize::End, true, Some(60))
                        .halign(Align::Start)
                        .with(|s| s.color = Some(t::fg().alpha(0.7))),
                );
            }
            let content = ui::row(vec![
                ui::icon(string(app, "icon"), 33.6).with(|s| s.margin.right = 14.0),
                ui::column(texts).valign(Align::Center).expand(true),
            ])
            .with(|s| {
                s.padding = Edges::all(8.4);
                s.height = Some(LAUNCHER_ROW_H);
            });
            ui::column(vec![
                ui::row(vec![]).with(|s| {
                    s.height = Some(1.0);
                    s.margin = Edges::all(2.0);
                    s.background = Some(t::widget_bg());
                }),
                selected(
                    button(
                        content,
                        Msg::Many(vec![
                            run(&["apps", "launch", string(app, "desktop")]),
                            Msg::Close("app_launcher"),
                        ]),
                        true,
                    ),
                    is_selected,
                ),
            ])
        })
        .collect();
    dialog(
        "app_launcher",
        panel(
            vec![search, nav_scroll(super::LAUNCHER_LIST, apps).expand(true)],
            604.0,
            42.0,
        )
        .with(|s| s.height = Some(614.0)),
    )
}

pub fn wallpapers(st: &State) -> Element<Msg> {
    let data = st.topic("wallpapers");
    let title = ui::row(vec![
        label("Wallpapers").with(|s| s.font_size = Some(19.6)),
        ui::spacer(),
        button(ui::text("󰑐"), run(&["wallpaper", "list"]), false)
            .with(|s| s.padding = Edges::vh(2.8, 9.8))
            .tooltip(format!("Rescan {}", string(data, "dir"))),
    ])
    .with(|s| s.margin.bottom = 8.0);
    let (_, sel_col, _) = super::wallpaper_cursor(st);
    let rows: Vec<_> = nav_rows(st, super::WALLPAPER_GRID)
        .map(|(sel_row, row)| {
            ui::row(
                items(row)
                    .iter()
                    .enumerate()
                    .map(|(c, w)| {
                        let thumb = button(
                            ui::image(string(w, "thumb"), true).with(|s| {
                                s.width = Some(WALLPAPER_THUMB_H * 16.0 / 9.0);
                                s.height = Some(WALLPAPER_THUMB_H);
                                s.radius = Radius::all(10.4);
                                s.background = Some(t::widget_bg());
                            }),
                            indexed("wallpaper", "set", w, "index"),
                            true,
                        )
                        .with(|s| {
                            s.padding = Edges::all(4.0);
                            s.margin = Edges::all(4.0);
                        });
                        outline(
                            selected(thumb, sel_row && c == sel_col),
                            flag(w, "active"),
                            2.0,
                        )
                        .tooltip(string(w, "name"))
                    })
                    .collect(),
            )
        })
        .collect();
    let body = if rows.is_empty() {
        ui::column(vec![
            glyph("󰸉", 84.0, t::fg().alpha(0.7)),
            ui::text_with(
                format!("Put .jpg or .png images in {}", string(data, "dir")),
                Ellipsize::None,
                true,
                None,
            ),
        ])
        .with(|s| s.padding = Edges::all(28.0))
    } else {
        nav_scroll(super::WALLPAPER_GRID, rows).with(|s| s.height = Some(WALLPAPER_LIST_H))
    };
    // A focused dialog so the arrow keys reach it.
    popup_dialog(st, "wallpapers", panel(vec![title, body], 652.0, 14.0))
}

pub fn clipboard(st: &State) -> Element<Msg> {
    let data = st.topic("clipboard");
    let rows: Vec<_> = nav_rows(st, super::CLIPBOARD_LIST)
        .map(|(is_selected, item)| {
            let color = match string(item, "kind") {
                "IMG" => t::orange(),
                "URL" => t::green(),
                "HEX" => t::magenta(),
                _ => t::accent(),
            };
            let kind = glyph(string(item, "icon"), 18.2, color).with(|s| {
                s.min_width = Some(47.3);
                s.min_height = Some(43.7);
                s.margin.right = 14.6;
                s.radius = Radius::all(9.1);
                s.background = Some(t::widget_bg());
            });
            let preview = ui::text_with(string(item, "preview"), Ellipsize::End, false, Some(52))
                .halign(Align::Start)
                .with(|s| s.font = Some(Font::Mono));
            let main = button(
                ui::row(vec![
                    kind,
                    ui::column(vec![preview, muted(string(item, "meta"), 11.9)])
                        .valign(Align::Center)
                        .expand(true),
                ]),
                Msg::Many(vec![
                    indexed("clipboard", "copy", item, "id"),
                    Msg::Close("clipboard"),
                ]),
                true,
            )
            .with(|s| {
                s.padding = Edges::vh(7.0, 8.4);
                s.height = Some(CLIPBOARD_ROW_H);
                if flag(item, "pinned") {
                    s.background = Some(t::widget_bg());
                }
            })
            .expand(true);
            let main = selected(main, is_selected);
            let action = |icon: &str, action: &str, color| {
                button(
                    ui::text(icon),
                    indexed("clipboard", action, item, "id"),
                    true,
                )
                .with(|s| {
                    s.color = Some(color);
                    s.width = Some(30.8);
                    s.margin.left = 2.0;
                })
            };
            ui::row(vec![
                main,
                action(
                    "󰐃",
                    "pin",
                    if flag(item, "pinned") {
                        t::accent()
                    } else {
                        t::fg().alpha(0.5)
                    },
                )
                .tooltip(if flag(item, "pinned") {
                    "Desfijar"
                } else {
                    "Fijar"
                }),
                action("󰆴", "delete", t::fg().alpha(0.5))
                    .hover({
                        let mut s = t::button(true, t::RADII).1;
                        s.color = Some(t::red());
                        s
                    })
                    .tooltip("Borrar"),
            ])
            .with(|s| s.margin = Edges::vh(2.0, 0.0))
        })
        .collect();
    let body = if rows.is_empty() {
        ui::column(vec![
            glyph("󰅇", 70.0, t::fg().alpha(0.6)).with(|s| s.margin.top = 70.0),
            ui::text(if data["count"].as_u64().unwrap_or(0) == 0 {
                "El historial está vacío"
            } else {
                "Sin resultados"
            }),
        ])
        .with(|s| {
            s.height = Some(168.0);
            s.color = Some(t::fg().alpha(0.6));
        })
    } else {
        nav_scroll(super::CLIPBOARD_LIST, rows).with(|s| s.height = Some(CLIPBOARD_LIST_H))
    };
    let footer = ui::row(vec![
        muted(
            "Enter copia el seleccionado · 󰐃 fija · solo en memoria",
            12.6,
        )
        .expand(true),
        button(ui::text("Limpiar"), run(&["clipboard", "clear"]), false)
            .with(|s| s.padding = Edges::vh(4.2, 12.6))
            .tooltip("Borra todo menos lo fijado"),
    ])
    .with(|s| s.margin.top = 8.0);
    dialog(
        "clipboard",
        panel(
            vec![
                header("󰅇", "Portapapeles", None),
                search("clipboard", &st.clipboard_query, false).with(|s| s.margin.bottom = 8.0),
                body,
                footer,
            ],
            576.0,
            28.0,
        ),
    )
}

pub fn display(st: &State) -> Element<Msg> {
    let data = st.topic("display");
    let rows = items(&data["modes"])
        .iter()
        .map(|m| {
            let active = flag(m, "current");
            let px = |key| {
                string(m, key)
                    .trim_end_matches("px")
                    .parse::<f32>()
                    .unwrap_or(16.0)
                    .clamp(0.0, 100.0)
            };
            let shape = ui::row(vec![])
                .with(|s| {
                    s.min_width = Some(px("w"));
                    s.min_height = Some(px("h"));
                    s.border_width = 2.0;
                    s.border_color = Some(if active {
                        t::accent()
                    } else {
                        t::fg().alpha(0.6)
                    });
                    s.radius = Radius::all(3.0);
                })
                .halign(Align::Center)
                .valign(Align::Center);
            let content = ui::row(vec![
                ui::overlay(vec![shape]).with(|s| {
                    s.width = Some(30.0);
                    s.margin.right = 11.2;
                }),
                label(string(m, "res"))
                    .with(|s| {
                        s.font = Some(Font::Mono);
                        s.font_size = Some(15.4);
                    })
                    .expand(true),
                glyph("󰄬", 16.8, t::accent()).visible(active),
            ]);
            outline(
                button(content, indexed("display", "set", m, "index"), true).with(|s| {
                    s.padding = Edges::vh(7.0, 9.8);
                    s.margin = Edges::vh(1.0, 0.0);
                    if active {
                        s.background = Some(t::hover());
                    }
                }),
                active,
                1.0,
            )
        })
        .collect();
    let mut children = vec![
        header(
            "󰍹",
            "Pantalla",
            Some(muted(
                format!("{} · {}", string(data, "output"), string(data, "current")),
                14.0,
            )),
        ),
        ui::scroll("display_modes", ui::column(rows)).with(|s| s.height = Some(252.0)),
    ];
    if flag(&data["auto"], "available") {
        let on = flag(&data["auto"], "enabled");
        let knob = ui::row(vec![])
            .with(|s| {
                s.width = Some(16.8);
                s.height = Some(16.8);
                s.radius = Radius::all(14.0);
                s.background = Some(if on { t::accent_fg() } else { t::fg() });
            })
            .halign(if on { Align::End } else { Align::Start });
        let switch = ui::overlay(vec![knob])
            .with(|s| {
                s.min_width = Some(39.2);
                s.min_height = Some(21.0);
                s.padding = Edges::all(2.0);
                s.radius = Radius::all(14.0);
                s.background = Some(if on { t::accent() } else { t::button_bg() });
            })
            .valign(Align::Center)
            .on_click(run(&["display", "auto-toggle"]));
        children.push(
            ui::row(vec![
                glyph("󰁌", 18.2, t::accent()).with(|s| s.margin.right = 10.9),
                label("Ajustar al tamaño de la ventana de VirtualBox").expand(true),
                switch.with(|s| s.margin.left = 8.0),
            ])
            .style(t::widget(t::RADII))
            .with(|s| {
                s.padding = Edges::vh(8.4, 11.2);
                s.margin.top = 8.0;
            }),
        );
    }
    children.push(
        muted(
            "La barra y los gaps de i3 se recolocan solos al cambiar el tamaño.",
            12.6,
        )
        .with(|s| s.margin.top = 8.0),
    );
    popup(st, panel(children, 416.0, 14.0))
}

pub fn keyboard(st: &State) -> Element<Msg> {
    let data = st.topic("keyboard");
    let layouts = items(&data["layouts"]);
    let mut children = vec![header("󰌌", "Teclado", None)];
    for layout in layouts {
        let active = flag(layout, "active");
        children.push(outline(
            button(
                ui::row(vec![
                    glyph(
                        "󰌌",
                        16.8,
                        if active {
                            t::accent()
                        } else {
                            t::fg().alpha(0.6)
                        },
                    )
                    .with(|s| s.margin.right = 10.1),
                    ui::text(string(layout, "code")).with(|s| {
                        s.min_width = Some(
                            42.0_f32.max(string(layout, "code").chars().count() as f32 * 8.0 + 8.0),
                        );
                        s.font_weight = Some(FontWeight::Bold);
                    }),
                    label(string(layout, "name")).expand(true),
                    glyph("󰄬", 16.8, t::accent()).visible(active),
                ]),
                indexed("keyboard", "set", layout, "index"),
                true,
            )
            .with(|s| {
                s.padding = Edges::vh(7.0, 9.8);
                s.margin = Edges::vh(1.0, 0.0);
                if active {
                    s.background = Some(t::hover());
                }
            }),
            active,
            1.0,
        ));
    }
    let locks = [("caps", "󰘲", "Bloq Mayús"), ("num", "󰎠", "Bloq Num")]
        .into_iter()
        .map(|(key, icon, text)| {
            let on = flag(data, key);
            ui::row(vec![
                glyph(
                    icon,
                    16.8,
                    if on {
                        t::accent_fg()
                    } else {
                        t::fg().alpha(0.6)
                    },
                )
                .with(|s| s.margin.right = 6.7),
                label(text),
            ])
            .style(t::widget(t::RADII))
            .with(|s| {
                s.padding = Edges::vh(7.0, 9.8);
                s.margin = Edges::vh(0.0, 4.0);
                s.color = Some(if on {
                    t::accent_fg()
                } else {
                    t::fg().alpha(0.6)
                });
                if on {
                    s.background = Some(t::yellow());
                }
            })
            .expand(true)
        })
        .collect();
    children.push(
        ui::row(locks)
            .homogeneous(true)
            .with(|s| s.margin.top = 8.0),
    );
    children.push(
        muted(
            if layouts.len() > 1 {
                "Super+Espacio cambia de distribución."
            } else {
                "Solo hay una distribución. Añade más con setxkbmap en ~/.config/i3/config."
            },
            12.6,
        )
        .with(|s| s.margin.top = 8.0),
    );
    popup(st, panel(children, 453.0, 14.0))
}
