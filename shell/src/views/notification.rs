//! Notification cards shared by toasts and the notification center.
use super::{
    qsnoti::{button, label, ph, run, BELL, X},
    Msg,
};
use crate::theme::{self, fg};
use crate::ui::{self, Align, Edges, Element, Ellipsize, FontWeight, Radius};
use serde_json::Value;

fn relative_time(n: &Value, now: i64) -> String {
    let Some(timestamp) = n["timestamp"].as_i64().filter(|t| *t > 0) else {
        // Cached notifications from before timestamps were stored.
        return match (n["time"]["hour"].as_str(), n["time"]["minute"].as_str()) {
            (Some(h), Some(m)) => format!("{h}:{m}"),
            _ => "ahora".into(),
        };
    };
    let elapsed = now.saturating_sub(timestamp).max(0);
    match elapsed {
        0..=59 => "ahora".into(),
        60..=3599 => format!("{} min", elapsed / 60),
        3600..=86399 => format!("{} h", elapsed / 3600),
        _ => format!("{} d", elapsed / 86400),
    }
}

pub(super) fn card(n: &Value, popup: bool, hovered: bool) -> Element<Msg> {
    let id = n["id"].as_i64().unwrap_or(0);
    let id_s = id.to_string();
    let str_value = |key: &str| n[key].as_str().unwrap_or("");
    let picture = if let Some(path) = n["image"].as_str().filter(|s| !s.is_empty()) {
        ui::image(path, true)
    } else if !str_value("app_icon").is_empty() {
        ui::icon(str_value("app_icon"), 24.0)
    } else {
        ph(BELL, 18.0)
    };
    let icon = ui::overlay(vec![picture
        .with(|s| {
            s.max_width = Some(36.0);
            s.max_height = Some(36.0);
            s.radius = Radius::all(11.0);
        })
        .halign(Align::Center)
        .valign(Align::Center)])
    .with(|s| {
        s.width = Some(36.0);
        s.height = Some(36.0);
        s.background = Some(fg().transparentize(0.90));
        s.radius = Radius::all(11.0);
    })
    .valign(Align::Start);
    let metadata = ui::row(vec![
        label(str_value("app_name"), 11.0),
        ui::spacer(),
        label(relative_time(n, chrono::Local::now().timestamp()), 11.0),
    ])
    .spacing(6.0)
    .with(|s| s.color = Some(fg().transparentize(0.35)));
    let title = label(str_value("summary"), 14.0).with(|s| s.font_weight = Some(FontWeight::Bold));
    let body = ui::text_with(str_value("body"), Ellipsize::None, true, None)
        .halign(Align::Start)
        .valign(Align::Start)
        .with(|s| {
            s.font_size = Some(13.0);
            s.color = Some(fg().transparentize(0.2));
        });
    let body = ui::scroll(
        format!(
            "notification_body_{}_{id}",
            if popup { "popup" } else { "list" }
        ),
        body,
    )
    .with(|s| s.max_height = Some(48.0));
    let close = button(
        ph(X, 15.0).expand(true),
        false,
        8.0,
        run(&["notify", "close", &id_s]),
    )
    .key(format!("notification_close_{id}"))
    .tooltip("Cerrar")
    .valign(Align::Start)
    .with(|s| {
        s.width = Some(26.0);
        s.height = Some(26.0);
        s.background = Some(if hovered {
            theme::hover()
        } else {
            ui::Color::TRANSPARENT
        });
        s.color = Some(fg().transparentize(0.35));
    });
    let mut parts = vec![ui::row(vec![
        icon,
        ui::column(vec![metadata, title, body])
            .spacing(2.0)
            .expand(true),
        close,
    ])
    .spacing(12.0)];
    if let Some(actions) = n["actions"].as_array().filter(|a| !a.is_empty()) {
        let buttons = actions
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let idx = a["index"].as_u64().unwrap_or(i as u64).to_string();
                button(
                    label(a["label"].as_str().unwrap_or(""), 13.0)
                        .halign(Align::Center)
                        .expand(true),
                    i == 0,
                    10.0,
                    run(&["notify", "action", &id_s, &idx]),
                )
                .key(format!("notification_action_{id}_{i}"))
                .expand(true)
                .with(|s| {
                    s.height = Some(34.0);
                    s.padding = Edges::vh(0.0, 8.0);
                    if i == 0 {
                        s.font_weight = Some(FontWeight::Bold);
                    }
                })
            })
            .collect();
        parts.push(ui::row(buttons).homogeneous(true).spacing(8.0));
    }
    let hover_key = if popup {
        "notifications_popup_hover"
    } else {
        "quicksettings_hover"
    };
    ui::column(parts)
        .spacing(10.0)
        .style(theme::floating_widget(popup, 12.0))
        .with(|s| {
            s.radius = Radius::all(18.0);
            if popup {
                s.width = Some(400.0);
                s.margin = Edges::all(12.0);
            } else {
                s.margin = Edges::ZERO;
                s.background = Some(fg().transparentize(0.965));
            }
            s.shadows
                .push(theme::inset_border_pub(fg().transparentize(0.91)));
        })
        .on_click(run(&[
            "notify",
            if popup { "dismiss" } else { "close" },
            &id_s,
        ]))
        .on_hover(move |h| {
            Msg::SetUi(
                hover_key,
                if h {
                    id
                } else if popup {
                    0
                } else {
                    -1
                },
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn relative_age_and_legacy_cache() {
        let n = json!({"timestamp": 1000});
        for (now, expected) in [
            (999, "ahora"),
            (1059, "ahora"),
            (1120, "2 min"),
            (4600, "1 h"),
            (87400, "1 d"),
        ] {
            assert_eq!(relative_time(&n, now), expected);
        }
        assert_eq!(
            relative_time(&json!({"time": {"hour":"9", "minute":"05"}}), 0),
            "9:05"
        );
    }
}
