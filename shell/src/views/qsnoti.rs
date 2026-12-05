//! Neutral quick controls and shared Phosphor glyphs.
use super::{Msg, State};
use crate::theme::{self, bg, fg};
use crate::ui::{self, Align, Direction, Edges, Element, Ellipsize, FontWeight, Radius, Style};

// Verified against the installed Phosphor-Bold GSUB ligatures.
pub(super) const BELL: &str = "\u{e0ce}";
const BELL_SLASH: &str = "\u{e0d4}";
const WIFI: &str = "\u{e4ea}";
const WIFI_X: &str = "\u{e4f4}";
const NETWORK: &str = "\u{edde}"; // network-bold (Ethernet)
const MIC: &str = "\u{e326}";
const MIC_SLASH: &str = "\u{e328}";
const MOON: &str = "\u{e330}";
const SUN: &str = "\u{e472}";
const SPEAKER: &str = "\u{e44a}";
const SPEAKER_X: &str = "\u{e45c}";
const TRASH: &str = "\u{e4a6}";
pub(super) const X: &str = "\u{e4f6}";

pub(super) fn ph(t: impl Into<String>, size: f32) -> Element<Msg> {
    ui::text(t).with(|s| {
        s.font_size = Some(size * 1.05);
        s.font = Some(ui::Font::Icons);
        s.font_weight = Some(FontWeight::Normal);
    })
}

pub(super) fn label(t: impl Into<String>, size: f32) -> Element<Msg> {
    ui::text_with(t, Ellipsize::End, false, None)
        .halign(Align::Start)
        .with(|s| s.font_size = Some(size))
}

pub(super) fn run(args: &[&str]) -> Msg {
    Msg::Run(args.iter().map(|s| (*s).into()).collect())
}

pub(super) fn button(child: Element<Msg>, primary: bool, radius: f32, msg: Msg) -> Element<Msg> {
    ui::row(vec![child])
        .with(|s| {
            s.background = Some(if primary {
                fg()
            } else {
                fg().transparentize(0.94)
            });
            s.color = Some(if primary { bg() } else { fg() });
            s.radius = Radius::all(radius);
        })
        .hover(Style {
            background: Some(if primary {
                fg().transparentize(0.12)
            } else {
                theme::hover()
            }),
            ..Style::new()
        })
        .pressed(Style {
            background: Some(if primary {
                fg().transparentize(0.22)
            } else {
                fg().transparentize(0.76)
            }),
            ..Style::new()
        })
        .on_click(msg)
}

fn tile(
    key: &'static str,
    name: &str,
    state: &str,
    glyph: &str,
    on: bool,
    msg: Msg,
) -> Element<Msg> {
    let content = ui::row(vec![
        ph(glyph, 20.0),
        ui::column(vec![
            label(name, 13.0).with(|s| s.font_weight = Some(FontWeight::Bold)),
            label(state, 11.0)
                .with(|s| s.color = Some(if on { bg() } else { fg() }.transparentize(0.32))),
        ])
        .spacing(2.0)
        .expand(true)
        .valign(Align::Center),
    ])
    .spacing(10.0);
    button(content, on, 16.0, msg).key(key).with(|s| {
        s.height = Some(62.0);
        s.padding = Edges::vh(0.0, 14.0);
    })
}

fn slider_row(topic: &'static str, level: f64, glyph: &str) -> Element<Msg> {
    ui::row(vec![
        ph(glyph, 20.0),
        ui::slider(
            (level / 100.0).clamp(0.0, 1.0) as f32,
            Direction::Row,
            fg().transparentize(0.90),
            fg(),
            8.0,
            move |v| run(&[topic, "set", &format!("{:.0}", v.clamp(0.0, 1.0) * 100.0)]),
        )
        .key(topic)
        .expand(true)
        .valign(Align::Center),
        label(format!("{level:.0}%"), 13.0)
            .halign(Align::End)
            .with(|s| {
                s.width = Some(40.0);
                s.color = Some(fg().transparentize(0.2));
            }),
    ])
    .spacing(12.0)
    .with(|s| s.height = Some(24.0))
}

pub(super) fn panel(st: &State) -> Element<Msg> {
    let notes = st.topic("notifications");
    let volume = st.topic("volume");
    let net = &st.topic("sys")["network"];
    let net_type = net["type"].as_str().unwrap_or("");
    let connected = matches!(net_type, "wifi" | "wired");
    let network = match net_type {
        "wired" => "Ethernet",
        "wifi" => net["ssid"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("Wi-Fi"),
        _ => "Sin conexión",
    };
    let dnd = notes["dnd"]["enabled"]
        .as_bool()
        .unwrap_or(notes["dnd"]["state"] == "on");
    let mic = volume["mute"]["state"] != "on";
    let dark = !theme::is_light();
    let tiles = ui::column(vec![
        ui::row(vec![
            tile(
                "qs_network",
                "Red",
                network,
                if net_type == "wired" {
                    NETWORK
                } else if connected {
                    WIFI
                } else {
                    WIFI_X
                },
                connected,
                Msg::Spawn("nm-connection-editor".into()),
            ),
            tile(
                "qs_dnd",
                "No molestar",
                if dnd { "Encendido" } else { "Apagado" },
                if dnd { BELL_SLASH } else { BELL },
                dnd,
                run(&["notify", "dnd"]),
            ),
        ])
        .homogeneous(true)
        .spacing(8.0),
        ui::row(vec![
            tile(
                "qs_mic",
                "Micrófono",
                if mic { "Activo" } else { "Silenciado" },
                if mic { MIC } else { MIC_SLASH },
                mic,
                run(&["volume", "mic-toggle"]),
            ),
            tile(
                "qs_theme",
                "Modo oscuro",
                if dark { "Encendido" } else { "Apagado" },
                if dark { MOON } else { SUN },
                dark,
                Msg::ThemeToggle,
            ),
        ])
        .homogeneous(true)
        .spacing(8.0),
    ])
    .spacing(8.0);
    let mut sliders = vec![slider_row(
        "volume",
        volume["level"].as_f64().unwrap_or(0.0),
        if volume["muted"].as_bool().unwrap_or(false) {
            SPEAKER_X
        } else {
            SPEAKER
        },
    )];
    if let Some(level) = st.topic("brightness")["level"].as_f64() {
        sliders.push(slider_row("brightness", level, SUN));
    }
    let sliders = ui::column(sliders)
        .spacing(12.0)
        .with(|s| s.padding = Edges::vh(4.0, 2.0));
    let divider = ui::row(vec![]).with(|s| {
        s.height = Some(1.0);
        s.background = Some(fg().transparentize(0.93));
    });
    let header = ui::row(vec![
        label("Notificaciones", 13.0).with(|s| s.font_weight = Some(FontWeight::Bold)),
        ui::spacer(),
        button(
            ui::row(vec![ph(TRASH, 14.0), label("Borrar", 12.0)]).spacing(6.0),
            false,
            8.0,
            run(&["notify", "clear"]),
        )
        .with(|s| {
            s.height = Some(28.0);
            s.padding = Edges::vh(0.0, 10.0);
        }),
    ]);
    let list = notes["notifications"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let items = if list.is_empty() {
        vec![
            ui::column(vec![ph(BELL, 48.0), label("Nada por aquí", 16.0)])
                .key("qs_empty")
                .spacing(12.0)
                .halign(Align::Center)
                .valign(Align::Center)
                .with(|s| {
                    s.color = Some(fg().transparentize(0.35));
                    s.min_height = Some(120.0);
                }),
        ]
    } else {
        list.iter()
            .map(|n| {
                super::notification::card(
                    n,
                    false,
                    n["id"].as_i64() == Some(st.ui("quicksettings_hover")),
                )
            })
            .collect()
    };
    let scroll = ui::scroll("quicksettings_list", ui::column(items).spacing(8.0)).expand(true);
    ui::column(vec![tiles, sliders, divider, header, scroll])
        .spacing(14.0)
        .style(theme::floating_widget(true, 16.0))
        .with(|s| {
            s.width = Some(400.0);
            s.radius = Radius::all(22.0);
            s.shadows
                .push(theme::inset_border_pub(fg().transparentize(0.91)));
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Kind, Screen};
    use crate::views::{osd, popups, BarPos};
    use serde_json::json;
    use std::collections::{HashMap, HashSet};

    fn state() -> State {
        State {
            pos: BarPos::Left,
            screen: Screen {
                width: 560,
                height: 780,
            },
            topics: HashMap::from([
                ("sys", json!({"network": {"type": "wifi", "ssid": "Casa"}})),
                (
                    "volume",
                    json!({"level": 37, "muted": false, "mute": {"state": "off"}}),
                ),
                (
                    "notifications",
                    json!({"dnd": {"enabled": false}, "notifications": []}),
                ),
            ]),
            open: HashSet::new(),
            launcher_query: String::new(),
            clipboard_query: String::new(),
            ui: HashMap::new(),
        }
    }

    fn walk<'a>(el: &'a Element<Msg>, out: &mut Vec<&'a Element<Msg>>) {
        out.push(el);
        match &el.kind {
            Kind::Box { children, .. } | Kind::Overlay { children } => {
                for child in children {
                    walk(child, out);
                }
            }
            Kind::Scroll { child, .. } => walk(child, out),
            _ => {}
        }
    }

    fn find<'a>(el: &'a Element<Msg>, key: &str) -> &'a Element<Msg> {
        let mut all = vec![];
        walk(el, &mut all);
        all.into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
    }

    fn assert_run(msg: &Msg, expected: &[&str]) {
        match msg {
            Msg::Run(args) => assert_eq!(args, expected),
            other => panic!("expected command, got {other:?}"),
        }
    }

    fn has_text(el: &Element<Msg>, expected: &str) -> bool {
        let mut all = vec![];
        walk(el, &mut all);
        all.iter()
            .any(|e| matches!(&e.kind, Kind::Text { text, .. } if text == expected))
    }

    #[test]
    fn tiles_emit_commands_and_show_service_states() {
        let mut st = state();
        let el = popups::quicksettings(&st);
        assert!(
            matches!(&find(&el, "qs_network").on_click, Some(Msg::Spawn(s)) if s == "nm-connection-editor")
        );
        assert_run(
            find(&el, "qs_dnd").on_click.as_ref().unwrap(),
            &["notify", "dnd"],
        );
        assert_run(
            find(&el, "qs_mic").on_click.as_ref().unwrap(),
            &["volume", "mic-toggle"],
        );
        assert!(matches!(
            find(&el, "qs_theme").on_click,
            Some(Msg::ThemeToggle)
        ));
        assert!(has_text(&el, "Casa"));
        assert!(has_text(&el, "Activo"));
        for (kind, state) in [("wired", "Ethernet"), ("none", "Sin conexión")] {
            st.topics.insert("sys", json!({"network": {"type": kind}}));
            assert!(has_text(&popups::quicksettings(&st), state));
        }
        st.topics.insert("volume", json!({"mute": {"state": "on"}}));
        st.topics
            .insert("notifications", json!({"dnd": {"enabled": true}}));
        let el = popups::quicksettings(&st);
        assert!(has_text(&el, "Silenciado"));
        assert_eq!(find(&el, "qs_dnd").style.background, Some(fg()));
        assert_eq!(
            find(&el, "qs_mic").style.background,
            Some(fg().transparentize(0.94))
        );
    }

    #[test]
    fn brightness_is_optional_and_sliders_emit_percent_commands() {
        let mut st = state();
        for level in [None, Some(80)] {
            if let Some(level) = level {
                st.topics.insert("brightness", json!({"level": level}));
            } else {
                st.topics.remove("brightness");
            }
            let el = popups::quicksettings(&st);
            let mut all = vec![];
            walk(&el, &mut all);
            assert_eq!(
                all.iter()
                    .filter(|e| matches!(e.kind, Kind::Slider { .. }))
                    .count(),
                if level.is_some() { 2 } else { 1 }
            );
            for topic in if level.is_some() {
                vec!["volume", "brightness"]
            } else {
                vec!["volume"]
            } {
                match &find(&el, topic).kind {
                    Kind::Slider {
                        on_change: Some(change),
                        track,
                        fill,
                        ..
                    } => {
                        assert_run(&change(0.42), &[topic, "set", "42"]);
                        assert_run(&change(0.0), &[topic, "set", "0"]);
                        assert_run(&change(1.0), &[topic, "set", "100"]);
                        assert_eq!(*fill, fg());
                        assert_eq!(*track, fg().transparentize(0.90));
                    }
                    _ => panic!("expected slider"),
                }
            }
        }
    }

    fn note() -> serde_json::Value {
        json!({"id": 42, "app_name": "Telegram", "summary": "Mensaje nuevo",
            "body": "Un mensaje para revisar la tarjeta con acciones y su ajuste de texto en varias líneas.",
            "timestamp": chrono::Local::now().timestamp() - 120,
            "actions": [{"label": "Responder", "index": 0}, {"label": "Marcar leído", "index": 1}]})
    }

    #[test]
    fn shared_cards_emit_actions_close_dismiss_and_hover() {
        for popup in [false, true] {
            let card = super::super::notification::card(&note(), popup, true);
            assert_run(
                card.on_click.as_ref().unwrap(),
                &["notify", if popup { "dismiss" } else { "close" }, "42"],
            );
            assert_run(
                find(&card, "notification_close_42")
                    .on_click
                    .as_ref()
                    .unwrap(),
                &["notify", "close", "42"],
            );
            for i in 0..2 {
                assert_run(
                    find(&card, &format!("notification_action_42_{i}"))
                        .on_click
                        .as_ref()
                        .unwrap(),
                    &["notify", "action", "42", &i.to_string()],
                );
            }
            let mut all = vec![];
            walk(&card, &mut all);
            assert_eq!(
                all.iter()
                    .filter(|e| e
                        .key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("notification_action_")))
                    .count(),
                2
            );
            let hover = card.on_hover.as_ref().unwrap();
            assert!(matches!(hover(true), Msg::SetUi(_, 42)));
            assert!(matches!(hover(false), Msg::SetUi(_, n) if n == if popup { 0 } else { -1 }));
        }
    }

    #[test]
    fn empty_center_shows_bell_and_message() {
        let el = popups::quicksettings(&state());
        let empty = find(&el, "qs_empty");
        assert!(has_text(empty, "Nada por aquí"));
        assert!(has_text(empty, BELL));
    }

    #[test]
    fn render_review_pngs_offscreen() {
        let mut st = state();
        st.topics.insert("brightness", json!({"level": 80}));
        let n = note();
        st.topics.insert(
            "notifications",
            json!({"dnd": {"enabled": false}, "notifications": [n.clone()], "popups": [n]}),
        );
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qsnoti");
        for (name, el, w, h) in [
            ("quicksettings", popups::quicksettings(&st), 560, 780),
            ("notification", osd::notifications(&st), 560, 260),
        ] {
            ui::render_to_png(&el, w, h, &out.join(format!("{name}.png"))).unwrap();
        }
        st.topics.remove("brightness");
        st.topics
            .insert("notifications", json!({"notifications": []}));
        ui::render_to_png(
            &popups::quicksettings(&st),
            560,
            780,
            &out.join("quicksettings_empty.png"),
        )
        .unwrap();
    }
}
