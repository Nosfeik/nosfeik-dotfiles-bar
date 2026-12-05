//! All real popup views, both bar positions and explicit scales. No live services.
use aylur_shell::{
    bus::TOPICS,
    ui::{self, scale::Scale, Element, Screen},
    views::{self, BarPos, Msg, State},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
fn main() -> Result<(), String> {
    let light = std::env::args().any(|a| a == "--light");
    aylur_shell::theme::set(if light {
        aylur_shell::theme::Theme::Light
    } else {
        aylur_shell::theme::Theme::Dark
    });
    let root = std::env::var_os("AYLUR_PARITY_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let out = std::env::var_os("AYLUR_PARITY_OUTPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            root.join(if light {
                "target/light-parity"
            } else {
                "target/round2-parity"
            })
        });
    std::env::set_var("AYLUR_SHELL_ASSETS", root.join("../eww/assets"));
    if light {
        std::env::set_var("XDG_CACHE_HOME", out.join("cache"));
    }
    let mut topics = HashMap::new();
    for &name in TOPICS {
        if let Ok(s) = std::fs::read_to_string(root.join(format!("reference/topics/{name}.json"))) {
            topics.insert(
                name,
                serde_json::from_str::<Value>(&s).map_err(|e| e.to_string())?,
            );
        }
    }
    let rog = root.join("target/rog/fixture.json");
    if let Ok(s) = std::fs::read_to_string(rog) {
        topics.insert("rog", serde_json::from_str(&s).map_err(|e| e.to_string())?);
    }
    topics.insert("tray",json!({"items":[{"id":"fixture","service":":1.2","path":"/Item","title":"Fixture","status":"Active","icon":{"name":"utilities-terminal"}}]}));
    topics.insert("tray_menu",json!({"root":{"id":0,"children":[{"id":1,"label":"Open","enabled":true,"visible":true},{"id":2,"label":"Quit","enabled":true,"visible":true}]}}));
    topics.insert(
        "wallpaper_background",
        json!({"path":root.join("../eww/assets/wallpapers/7.jpeg")}),
    );
    if light {
        let player = json!({"name":"spotify","busName":"org.mpris.MediaPlayer2.spotify",
            "icon":"\u{F1BC}","artist":"M83","title":"Midnight City","cover":root.join("../eww/assets/wallpapers/1.jpeg"),
            "status":"Playing","length":245,"lengthStr":"4:05","volume":65,
            "canPlay":true,"canNext":true,"canPrev":true,"shuffle":true,"loop":"Playlist"});
        topics.insert("media", json!({"preferred":player,"players":[player]}));
        topics.insert(
            "media_positions",
            json!({"spotify":{"position":98,"positionStr":"1:38"}}),
        );
        topics.insert("apps", json!([
            {"name":"Terminal", "desktop":"terminal.desktop", "description":"Abrir una terminal", "icon":"utilities-terminal"},
            {"name":"Archivos", "desktop":"files.desktop", "description":"Explorar carpetas", "icon":"system-file-manager"}
        ]));
        let notes = json!([{"id":1,"app_name":"Sistema","summary":"Tema claro activo",
            "body":"Texto legible, acciones y avisos sobre superficies claras.","time":{"hour":"12","minute":"34"},
            "actions":[{"id":"open","label":"Abrir","index":0}]}]);
        topics.insert(
            "notifications",
            json!({"count":1,"icon":"\u{F116B}","dnd":{"state":"off","icon":"\u{F009A}"},
            "notifications":notes,"popups":notes}),
        );
    }
    for scale in [1.0, 1.6] {
        for pos in [BarPos::Left, BarPos::Top] {
            let st = State {
                pos,
                screen: Screen {
                    width: 1600,
                    height: 1000,
                },
                topics: topics.clone(),
                open: HashSet::new(),
                launcher_query: String::new(),
                clipboard_query: String::new(),
                ui: HashMap::new(),
            };
            let views: Vec<(&str, Element<Msg>)> = vec![
                ("systray", views::tray::popup(&st, st.screen)),
                ("tray_menu", views::tray::menu(&st, st.screen)),
                ("rog", views::rog::panel(&st, st.screen)),
                ("calendar", views::popups::calendar(&st)),
                ("media", views::popups::media(&st)),
                ("quicksettings", views::popups::quicksettings(&st)),
                ("powermenu", views::popups::powermenu(&st)),
                ("app_launcher", views::tools::app_launcher(&st)),
                ("clipboard", views::tools::clipboard(&st)),
                ("wallpapers", views::tools::wallpapers(&st)),
                ("display", views::tools::display(&st)),
                ("keyboard", views::tools::keyboard(&st)),
                ("osd", views::osd::volume(&st)),
                ("notifications", views::osd::notifications(&st)),
            ];
            for (name, el, w, h) in [
                ("bar_left", views::bar::vertical(&st), 53, 1000),
                ("bar_top", views::bar::horizontal(&st), 1600, 35),
            ] {
                ui::render_to_png_scaled(
                    el,
                    w,
                    h,
                    Scale::new(scale),
                    None,
                    &out.join(format!("{scale}/{pos:?}-{name}.png")),
                )?;
            }
            for (name, el) in views {
                ui::render_to_png_scaled(
                    el,
                    1600,
                    1000,
                    Scale::new(scale),
                    None,
                    &out.join(format!("{scale}/{pos:?}-{name}.png")),
                )?;
            }
        }
    }
    Ok(())
}
