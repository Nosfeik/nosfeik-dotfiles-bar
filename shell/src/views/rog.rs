//! Native ROG dialog, sharing Aylur's floating widgets and button styles.
use super::{Msg, State};
use crate::services::rog::profile_name;
use crate::theme::*;
use crate::ui::{self, Align, Color, Direction, Edges, Element, FontWeight};
use serde_json::Value;

fn run(args: Vec<String>) -> Msg {
    Msg::Run(std::iter::once("rog".into()).chain(args).collect())
}
fn command(key: &str, value: impl ToString) -> Msg {
    run(vec![key.into(), value.to_string()])
}
/// Profile names as in the header's segmented control (asusctl's names).
pub(super) fn short_profile(id: u64) -> String {
    match id {
        2 => "Quiet".into(),
        0 => "Balanced".into(),
        1 => "Performance".into(),
        _ => profile_name(id as u32),
    }
}

fn text(s: impl Into<String>) -> Element<Msg> {
    ui::text(s).halign(Align::Start)
}
fn hint(s: impl Into<String>) -> Element<Msg> {
    ui::text_with(s, ui::Ellipsize::None, true, None)
        .halign(Align::Start)
        .with(|s| {
            s.font_size = Some(11.0);
            s.color = Some(fg().alpha(0.5));
        })
}
fn button(label: impl Into<String>, selected: bool, msg: Msg) -> Element<Msg> {
    let (mut normal, hover, active) = crate::theme::button(false, 9.0);
    if selected {
        normal.background = Some(fg());
        normal.color = Some(bg());
    }
    ui::row(vec![text(label).expand(true).halign(Align::Center)])
        .style(normal)
        .hover(hover)
        .pressed(active)
        .with(|s| {
            s.padding = Edges::vh(7.0, 9.0);
            s.font_size = Some(12.0);
        })
        .on_click(msg)
}
fn card(title: &str, children: Vec<Element<Msg>>) -> Element<Msg> {
    let mut items = vec![text(title).with(|s| {
        s.font_weight = Some(FontWeight::Bold);
        s.font_size = Some(12.0);
        s.color = Some(fg().alpha(0.55));
    })];
    items.extend(children);
    ui::column(items)
        .spacing(10.0)
        .style(widget(16.0))
        .with(|s| s.padding = Edges::all(18.0))
}
fn profiles(data: &Value, key: &str, selected: &Value) -> Element<Msg> {
    ui::row(
        data["profiles"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter_map(|p| {
                let id = p["id"].as_u64()?;
                Some(
                    button(
                        short_profile(id),
                        selected.as_u64() == Some(id),
                        command(key, id),
                    )
                    .with(|s| {
                        s.background = Some(if selected.as_u64() == Some(id) {
                            fg()
                        } else {
                            Color::TRANSPARENT
                        });
                        s.color = Some(if selected.as_u64() == Some(id) {
                            bg()
                        } else {
                            fg().alpha(0.55)
                        });
                        s.padding = Edges::vh(8.0, 14.0);
                        s.font_size = Some(13.0);
                    }),
                )
            })
            .collect(),
    )
    .spacing(4.0)
    .homogeneous(true)
}
fn range(
    label: &str,
    key: Vec<String>,
    value: Option<i64>,
    min: i64,
    max: i64,
    step: i64,
    unit: &str,
) -> Element<Msg> {
    let enabled = value.is_some() && min >= 0 && max > min;
    let header = ui::row(vec![
        text(label).expand(true),
        text(
            value
                .map(|n| format!("{n}{unit}"))
                .unwrap_or_else(|| "No disponible".into()),
        )
        .with(|s| s.color = Some(if enabled { fg() } else { fg().alpha(0.4) })),
    ]);
    let fraction = if enabled {
        (value.unwrap() - min) as f32 / (max - min) as f32
    } else {
        0.0
    };
    let track = if enabled {
        ui::slider(fraction, Direction::Row, button_bg(), fg(), 6.0, move |v| {
            let n = (min + (((max - min) as f32 * v / step as f32).round() as i64) * step)
                .clamp(min, min + (max - min) / step * step);
            let mut args = key.clone();
            args.push(n.to_string());
            run(args)
        })
        .with(|s| s.height = Some(18.0))
    } else {
        ui::progress(0.0, Direction::Row, button_bg(), fg().alpha(0.2), 6.0)
            .with(|s| s.height = Some(18.0))
    };
    ui::column(vec![header, track])
        .spacing(2.0)
        .with(|s| s.font_size = Some(12.0))
}
fn attr_range(data: &Value, name: &str, label: &str, unit: &str) -> Element<Msg> {
    let a = &data["attrs"][name];
    let value = a["value"].as_i64();
    let min = a["min"].as_i64().unwrap_or(-1);
    let max = a["max"].as_i64().unwrap_or(-1);
    let mut rows = vec![range(
        label,
        vec!["attr".into(), name.into()],
        value,
        min,
        max,
        a["step"].as_i64().unwrap_or(1).max(1),
        unit,
    )];
    if value.is_none() || min < 0 || max <= min {
        rows.push(hint("Sin rango disponible · PPT desactivado o sin soporte"));
    }
    ui::column(rows).spacing(1.0)
}
// Keys are bounded by the three firmware fan names. The source/profile tag
// invalidates pending edits on profile changes or a new firmware read-back.
const FAN_KEYS: [[&str; 8]; 3] = [
    [
        "rog_c0", "rog_c1", "rog_c2", "rog_c3", "rog_c4", "rog_c5", "rog_c6", "rog_c7",
    ],
    [
        "rog_g0", "rog_g1", "rog_g2", "rog_g3", "rog_g4", "rog_g5", "rog_g6", "rog_g7",
    ],
    [
        "rog_m0", "rog_m1", "rog_m2", "rog_m3", "rog_m4", "rog_m5", "rog_m6", "rog_m7",
    ],
];
const FAN_EDITOR_KEYS: [&str; 3] = ["rog_cpu_editor", "rog_gpu_editor", "rog_mid_editor"];

fn fan_editor(st: &State, f: &Value, profile: u64) -> Element<Msg> {
    use std::hash::{Hash, Hasher};
    let name = f["name"].as_str().unwrap_or("Ventilador");
    let Some(index) = ["CPU", "GPU", "MID"].iter().position(|n| *n == name) else {
        return hint(format!("{name}: edición no disponible"));
    };
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (profile, name, f["temp"].to_string(), f["pwm"].to_string()).hash(&mut hash);
    let tag = (hash.finish() & 0x7fff_ffff) as i64;
    let mut draft = f.clone();
    for i in 0..8 {
        if let Some(v) = st.ui.get(FAN_KEYS[index][i]).filter(|v| **v >> 16 == tag) {
            draft["temp"][i] = serde_json::json!((v >> 8) & 255);
            draft["pwm"][i] = serde_json::json!(v & 255);
        }
    }
    let mut items = vec![text(name).with(|s| s.font_weight = Some(FontWeight::Bold))];
    if let Some(path) = crate::services::rog::chart_path(&draft) {
        items.push(ui::image(path, false).with(|s| s.height = Some(120.0)));
    }
    items.push(ui::row(vec![hint("30 °C").expand(true), hint("100 °C")]));
    let expanded = st.ui.get(FAN_EDITOR_KEYS[index]).copied().unwrap_or(0) != 0;
    items.push(button(
        "Editar puntos",
        expanded,
        Msg::SetUi(FAN_EDITOR_KEYS[index], i64::from(!expanded)),
    ));
    if expanded {
        items.push(hint("Punto · temperatura °C · PWM 0–255"));
        for i in 0..8 {
            let t = draft["temp"][i].as_i64().unwrap_or(0);
            let p = draft["pwm"][i].as_i64().unwrap_or(0);
            let mut row = vec![hint(format!("{}", i + 1)).with(|s| s.width = Some(10.0))];
            for (value, is_temp) in [(t, true), (p, false)] {
                for delta in [-1, 0, 1] {
                    if delta == 0 {
                        row.push(
                            text(value.to_string())
                                .halign(Align::Center)
                                .expand(true)
                                .with(|s| s.font_size = Some(11.0)),
                        );
                    } else {
                        let (min, max) = if is_temp {
                            (
                                if i == 0 {
                                    0
                                } else {
                                    draft["temp"][i - 1].as_i64().unwrap_or(0) + 1
                                },
                                if i == 7 {
                                    255
                                } else {
                                    draft["temp"][i + 1].as_i64().unwrap_or(255) - 1
                                },
                            )
                        } else {
                            (0, 255)
                        };
                        let next = (value + delta).max(min).min(max);
                        let (nt, np) = if is_temp { (next, p) } else { (t, next) };
                        row.push(
                            button(
                                if delta < 0 { "−" } else { "+" },
                                false,
                                Msg::SetUi(FAN_KEYS[index][i], (tag << 16) | (nt << 8) | np),
                            )
                            .with(|s| {
                                s.padding = Edges::vh(3.0, 5.0);
                                s.font_size = Some(11.0);
                            }),
                        );
                    }
                }
            }
            items.push(ui::row(row).spacing(3.0));
        }
        items.push(button(
            "Aplicar",
            false,
            run(vec![
                "fan-curve".into(),
                profile.to_string(),
                draft.to_string(),
            ]),
        ));
    }
    ui::column(items)
        .spacing(6.0)
        .expand(true)
        .style(widget(12.0))
        .with(|s| {
            s.padding = Edges::all(12.0);
            s.background = Some(bg().mix(fg(), 0.98));
        })
}
pub fn panel(st: &State, screen: ui::Screen) -> Element<Msg> {
    let d = st.topic("rog");
    if d["available"].as_bool() != Some(true) {
        let panel = ui::column(vec![text("asusd no está disponible")])
            .style(floating_widget(true, 24.0))
            .halign(Align::Center)
            .valign(Align::Center)
            .on_click(Msg::Many(vec![]));
        return ui::row(vec![panel.expand(true)]).on_click(Msg::Close("rog"));
    }
    let header = ui::row(vec![
        ui::column(vec![
            text("ROG Control Center").with(|s| {
                s.font_size = Some(22.0);
                s.font_weight = Some(FontWeight::Bold);
            }),
            hint(d["model"].as_str().unwrap_or("ROG")).with(|s| s.font_size = Some(12.0)),
        ])
        .spacing(3.0)
        .expand(true),
        profiles(d, "profile", &d["profile"])
            .style(widget(12.0))
            .with(|s| s.padding = Edges::all(4.0)),
        button("×", false, Msg::Close("rog")).with(|s| {
            s.width = Some(36.0);
            s.height = Some(36.0);
            s.padding = Edges::all(0.0);
            s.font_size = Some(18.0);
        }),
    ])
    .spacing(12.0)
    .valign(Align::Start);
    let battery = &st.topic("sys")["battery"];
    let status = match battery["status"].as_str().unwrap_or("Unknown") {
        "Not charging" => "sin cargar",
        "Charging" => "cargando",
        "Discharging" => "descargando",
        "Full" => "carga completa",
        other => other,
    };
    let battery = card(
        "BATERÍA",
        vec![
            ui::row(vec![
                text(
                    battery["percent"]
                        .as_f64()
                        .map(|n| format!("{n:.0}%"))
                        .unwrap_or_else(|| "—".into()),
                )
                .with(|s| {
                    s.font_size = Some(40.0);
                    s.font_weight = Some(FontWeight::Bold);
                }),
                hint(format!(
                    "{} · {status}",
                    if battery["on_ac"] == true {
                        "con corriente"
                    } else {
                        "con batería"
                    }
                ))
                .expand(true)
                .valign(Align::Center),
            ])
            .spacing(6.0),
            range(
                "Límite de carga",
                vec!["charge-limit".into()],
                d["charge_limit"].as_i64(),
                20,
                100,
                5,
                "%",
            ),
            button(
                "Carga completa una vez",
                false,
                run(vec!["full-charge".into()]),
            ),
        ],
    );
    let k = &d["keyboard"];
    let mut keyboard = vec![ui::row(
        k["levels"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter_map(|v| {
                let n = v.as_u64()?;
                let title = match n {
                    0 => "Apagado",
                    1 => "Bajo",
                    2 => "Medio",
                    3 => "Alto",
                    _ => return None,
                };
                Some(
                    button(title, k["brightness"] == *v, command("brightness", n))
                        .with(|s| s.padding = Edges::vh(9.0, 3.0))
                        .expand(true),
                )
            })
            .collect(),
    )
    .spacing(4.0)
    .homogeneous(true)];
    if k["static_colour"].as_bool() == Some(true) {
        keyboard.push(hint("Color estático"));
        keyboard.push(
            ui::row(
                [
                    (230, 112, 144),
                    (81, 164, 231),
                    (67, 195, 131),
                    (144, 119, 231),
                    (238, 238, 238),
                    (166, 0, 0),
                ]
                .into_iter()
                .map(|(r, g, b)| {
                    let selected = k["colour"] == serde_json::json!([r, g, b]);
                    ui::row(vec![])
                        .on_click(run(vec![
                            "colour".into(),
                            r.to_string(),
                            g.to_string(),
                            b.to_string(),
                        ]))
                        .tooltip(format!("RGB {r}, {g}, {b}"))
                        .with(|s| {
                            s.width = Some(30.0);
                            s.height = Some(26.0);
                            s.radius = ui::Radius::all(8.0);
                            s.background = Some(Color::rgb(r, g, b));
                            s.border_width = if selected { 2.0 } else { 0.0 };
                            s.border_color = Some(fg());
                        })
                })
                .collect(),
            )
            .spacing(8.0),
        );
    }
    if k.is_null() {
        keyboard.push(hint("Iluminación no disponible"));
    }
    let keyboard = card("TECLADO", keyboard);
    let od = d["attrs"]["panel_overdrive"]["value"].as_i64();
    let mut power = vec![ui::row(vec![
        text("Overdrive").expand(true),
        if let Some(n) = od {
            ui::row(vec![ui::row(vec![])
                .with(|s| {
                    s.width = Some(16.0);
                    s.height = Some(16.0);
                    s.radius = ui::Radius::all(8.0);
                    s.background = Some(if n != 0 { bg() } else { fg().alpha(0.55) });
                })
                .halign(if n != 0 { Align::End } else { Align::Start })
                .expand(true)])
            .with(|s| {
                s.width = Some(40.0);
                s.height = Some(22.0);
                s.padding = Edges::all(3.0);
                s.radius = ui::Radius::all(11.0);
                s.background = Some(if n != 0 { fg() } else { button_bg() });
            })
            .on_click(run(vec![
                "attr".into(),
                "panel_overdrive".into(),
                if n == 0 { "1" } else { "0" }.into(),
            ]))
        } else {
            hint("No disponible")
        },
    ])];
    for (name, label) in [("gpu_mux_mode", "Modo MUX"), ("dgpu_disable", "dGPU")] {
        power.push(
            ui::row(vec![
                text(label).expand(true),
                hint(match (name, d["attrs"][name]["value"].as_i64()) {
                    ("gpu_mux_mode", Some(0)) => "dGPU (Ultimate)".into(),
                    ("gpu_mux_mode", Some(1)) => "Híbrido".into(),
                    ("dgpu_disable", Some(0)) => "Activa".into(),
                    ("dgpu_disable", Some(1)) => "Apagada".into(),
                    (_, Some(v)) => v.to_string(),
                    (_, None) => "no disponible".into(),
                }),
            ])
            .tooltip("Solo lectura · requiere reiniciar"),
        );
    }
    power.push(ui::row(vec![
        text("PPT").expand(true),
        button(
            if d["ppt_enabled"] == true {
                "Desactivar"
            } else {
                "Activar"
            },
            false,
            command("ppt", d["ppt_enabled"] != true),
        ),
    ]));
    if d["ppt_enabled"] == true {
        for (name, label, unit) in [
            ("nv_dynamic_boost", "Boost dinámico NVIDIA", " W"),
            ("nv_temp_target", "Temperatura objetivo", " °C"),
            ("nv_tgp", "Potencia GPU (TGP)", " W"),
            ("ppt_pl1_spl", "CPU sostenida (PL1)", " W"),
            ("ppt_pl2_sppt", "CPU corta (PL2)", " W"),
            ("ppt_pl3_fppt", "CPU pico (PL3)", " W"),
        ] {
            power.push(attr_range(d, name, label, unit));
        }
    } else {
        power.push(hint("Activa PPT para ajustar TGP, boost y PL1–PL3"));
    }
    let power = card("PANTALLA Y GPU", power).with(|s| s.font_size = Some(13.0));
    let columns = ui::row(vec![
        battery.expand(true),
        keyboard.expand(true),
        power.expand(true),
    ])
    .spacing(14.0)
    .homogeneous(true);
    let fans = d["fans"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let enabled = !fans.is_empty() && fans.iter().all(|f| f["enabled"] == true);
    let mut fan_header = vec![hint(format!(
        "VENTILADORES · {}",
        d["profile"]
            .as_u64()
            .map(short_profile)
            .unwrap_or_default()
            .to_uppercase()
    ))
    .expand(true)
    .with(|s| s.font_weight = Some(FontWeight::Bold))];
    if !fans.is_empty() {
        fan_header.push(button(
            "Curvas personalizadas",
            enabled,
            command("fans", !enabled),
        ));
        fan_header.push(button(
            "Restablecer",
            false,
            Msg::Many(
                FAN_KEYS
                    .iter()
                    .flatten()
                    .map(|key| Msg::SetUi(key, -1))
                    .chain(std::iter::once(run(vec![
                        "fan-defaults".into(),
                        d["profile"].to_string(),
                    ])))
                    .collect(),
            ),
        ));
    }
    let fan_rows = vec![
        ui::row(fan_header).spacing(6.0),
        if fans.is_empty() {
            hint("Curvas no disponibles para este perfil")
        } else {
            ui::row(
                fans.iter()
                    .map(|f| fan_editor(st, f, d["profile"].as_u64().unwrap_or(0)))
                    .collect(),
            )
            .spacing(14.0)
            .homogeneous(true)
        },
    ];
    let fan_card = ui::column(fan_rows)
        .spacing(12.0)
        .style(widget(16.0))
        .with(|s| s.padding = Edges::all(18.0));
    let mut body = vec![columns, fan_card];
    if let Some(error) = d["error"].as_str() {
        body.insert(0, text(error).with(|s| s.color = Some(red())));
    }
    let width = (screen.width as f32 - 2.0 * WM_GAPS).clamp(320.0, 880.0);
    let max_height = (screen.height as f32 - 2.0 * WM_GAPS).max(1.0);
    // Measure the real header with the same width and font inheritance as the
    // panel. The scroll viewport takes the remaining space; its natural height
    // comes from the body, so shorter topics do not leave a fixed empty box.
    let header = header.key("rog_header").valign(Align::Start);
    let header_height = ui::locate(&header, width - 48.0, max_height, "rog_header")
        .map(|r| r.3)
        .unwrap_or(48.0);
    let content = ui::scroll("rog_content", ui::column(body).spacing(14.0))
        .key("rog_viewport")
        .with(|s| s.max_height = Some((max_height - 48.0 - 14.0 - header_height).max(1.0)));
    let panel = ui::column(vec![header, content])
        .key("rog_panel")
        .spacing(14.0)
        .style(floating_widget(true, 24.0))
        .with(|s| {
            s.radius = ui::Radius::all(20.0);
            s.width = Some(width);
            s.max_height = Some(max_height);
        })
        .halign(Align::Center)
        .valign(Align::Center)
        .on_click(Msg::Many(vec![]));
    ui::row(vec![panel.expand(true)]).on_click(Msg::Close("rog"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::{HashMap, HashSet};

    fn state() -> State {
        let fan = json!({"name":"CPU", "temp":[0,54,57,60,63,66,69,72],
            "pwm":[2,28,38,58,63,102,124,175], "enabled":false});
        State {
            pos: super::super::BarPos::Left,
            screen: ui::Screen {
                width: 1600,
                height: 1000,
            },
            topics: HashMap::from([(
                "rog",
                json!({"available":true,"model":"ROG",
                "profile":0,"profiles":[{"id":0}],"fans":[fan],"ppt_enabled":false}),
            )]),
            open: HashSet::new(),
            launcher_query: String::new(),
            clipboard_query: String::new(),
            ui: HashMap::new(),
        }
    }
    fn messages(el: &Element<Msg>) -> Vec<Msg> {
        let mut out = el.on_click.iter().cloned().collect::<Vec<_>>();
        match &el.kind {
            ui::Kind::Box { children, .. } => {
                for c in children {
                    out.extend(messages(c));
                }
            }
            ui::Kind::Scroll { child, .. } => out.extend(messages(child)),
            _ => {}
        }
        out
    }
    fn payload(el: &Element<Msg>) -> Value {
        messages(el)
            .into_iter()
            .find_map(|m| match m {
                Msg::Run(a) if a.get(1).is_some_and(|s| s == "fan-curve") => {
                    Some(serde_json::from_str(&a[3]).unwrap())
                }
                _ => None,
            })
            .unwrap()
    }
    #[test]
    fn fan_editors_are_collapsed_and_independent() {
        let mut st = state();
        let fan = st.topic("rog")["fans"][0].clone();
        let collapsed = messages(&fan_editor(&st, &fan, 0));
        assert!(collapsed
            .iter()
            .any(|m| matches!(m, Msg::SetUi("rog_cpu_editor", 1))));
        assert!(!collapsed
            .iter()
            .any(|m| matches!(m, Msg::Run(a) if a.get(1).is_some_and(|s| s == "fan-curve"))));
        st.ui.insert(FAN_EDITOR_KEYS[1], 1);
        assert!(!messages(&fan_editor(&st, &fan, 0))
            .iter()
            .any(|m| matches!(m, Msg::Run(_))));
        st.ui.insert(FAN_EDITOR_KEYS[0], 1);
        assert_eq!(payload(&fan_editor(&st, &fan, 0)), fan);
    }
    #[test]
    fn editing_is_local_and_profile_scoped() {
        let mut st = state();
        st.ui.insert(FAN_EDITOR_KEYS[0], 1);
        let original = st.topic("rog")["fans"][0].clone();
        let editor = fan_editor(&st, &original, 0);
        // First point's temperature minus is clamped to zero; plus becomes one.
        let edits = messages(&editor)
            .into_iter()
            .filter_map(|m| match m {
                Msg::SetUi(k, v) if FAN_KEYS[0].contains(&k) => Some((k, v)),
                _ => None,
            })
            .collect::<Vec<_>>();
        st.ui.insert(edits[1].0, edits[1].1);
        let pending = payload(&fan_editor(&st, &original, 0));
        assert_eq!(pending["temp"][0], 1);
        assert_eq!(pending["pwm"], original["pwm"]);
        assert_eq!(st.topic("rog")["fans"][0], original);
        assert_eq!(payload(&fan_editor(&st, &original, 2)), original);
        let mut refreshed = original.clone();
        refreshed["pwm"][0] = json!(3);
        assert_eq!(payload(&fan_editor(&st, &refreshed, 0)), refreshed);
    }
    #[test]
    fn panel_and_scroll_viewport_fit_monitor_at_live_scale() {
        let st = state();
        for height in [1000, 650] {
            let mut el = panel(
                &st,
                ui::Screen {
                    width: 1600,
                    height,
                },
            );
            ui::scale::Scale::new(1.6).element(&mut el);
            let h = height as f32 * 1.6;
            let p = ui::locate(&el, 2560.0, h, "rog_panel").unwrap();
            let v = ui::locate(&el, 2560.0, h, "rog_viewport").unwrap();
            assert!(p.1 >= 18.0 && p.1 + p.3 <= h - 18.0, "{p:?}");
            assert!(v.1 + v.3 <= p.1 + p.3 - 31.0, "panel={p:?}, viewport={v:?}");
            // Disabled PPT exposes its toggle without six range controls.
            let commands = messages(&el);
            assert!(commands
                .iter()
                .any(|m| matches!(m, Msg::Run(a) if a == &["rog", "ppt", "true"])));
            assert!(!commands
                .iter()
                .any(|m| matches!(m, Msg::Run(a) if a.get(1).is_some_and(|s| s == "attr"))));
        }
    }
}
