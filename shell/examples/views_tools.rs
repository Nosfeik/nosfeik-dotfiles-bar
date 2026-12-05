//! Offscreen comparison fixtures for all five tool menus, without X11.
use aylur_shell::{
    ui::{self, Color, Screen},
    views::{self, bar, tools, BarPos, Msg, State},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
fn main() -> Result<(), String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("target/shots/views_tools");
    let mut st = State {
        pos: BarPos::Left,
        screen: Screen {
            width: 1566,
            height: 840,
        },
        topics: HashMap::new(),
        open: HashSet::new(),
        launcher_query: String::new(),
        clipboard_query: String::new(),
        ui: HashMap::new(),
    };
    for name in [
        "apps",
        "wallpapers",
        "clipboard",
        "display",
        "keyboard",
        "sys",
        "wm",
        "volume",
        "notifications",
        "media",
        "media_positions",
    ] {
        let bytes = std::fs::read(root.join(format!("reference/topics/{name}.json")))
            .map_err(|e| e.to_string())?;
        st.topics.insert(
            name,
            serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string())?,
        );
    }
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let assets = root.join("../eww/assets/wallpapers");
    // The service publishes pre-scaled PNG thumbnails, not the full JPEGs.
    for i in 1..=7 {
        image::open(assets.join(format!("{i}.jpeg")))
            .map_err(|e| e.to_string())?
            .resize_to_fill(192, 108, image::imageops::FilterType::Triangle)
            .save(out.join(format!("thumb-{i}.png")))
            .map_err(|e| e.to_string())?;
    }
    st.topics.insert(
        "wallpaper_background",
        json!({"path":assets.join("7.jpeg")}),
    );
    if let Some(rows) = st
        .topics
        .get_mut("wallpapers")
        .and_then(|v| v["rows"].as_array_mut())
    {
        for row in rows {
            if let Some(walls) = row.as_array_mut() {
                for w in walls {
                    w["thumb"] = json!(out.join(format!(
                        "thumb-{}.png",
                        w["index"].as_u64().unwrap_or(0) + 1
                    )));
                }
            }
        }
    }
    if let Some(apps) = st.topics.get_mut("apps").and_then(Value::as_array_mut) {
        for app in apps {
            app["icon"] = json!(std::path::Path::new(app["icon"].as_str().unwrap_or(""))
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("application-x-executable"));
        }
    }
    type View = fn(&State) -> ui::Element<Msg>;
    let views: [(&str, View); 5] = [
        ("app_launcher", tools::app_launcher),
        ("wallpapers", tools::wallpapers),
        ("clipboard", tools::clipboard),
        ("display", tools::display),
        ("keyboard", tools::keyboard),
    ];
    for expanded in [false, true] {
        if expanded {
            st.topics.insert("clipboard",json!({"count":4,"items":[
                {"id":1,"kind":"TXT","icon":"󰦨","preview":"A copied note","meta":"1 línea · 16:48","pinned":true},
                {"id":2,"kind":"URL","icon":"󰖟","preview":"https://example.com","meta":"Enlace · 16:49"},
                {"id":3,"kind":"HEX","icon":"󰏘","preview":"#51a4e7","meta":"Color · 16:50"},
                {"id":4,"kind":"IMG","icon":"󰋩","preview":"Imagen","meta":"1920 × 1080 · 16:51"}]}));
            st.topics.insert("keyboard",json!({"caps":true,"num":true,"layouts":[{"index":0,"code":"us","name":"Inglés (EE. UU.)","active":true},{"index":1,"code":"latam","name":"Español (Latinoamérica)"}]}));
        }
        for pos in [BarPos::Left, BarPos::Top] {
            st.pos = pos;
            for (name, view) in views {
                let background = ui::spacer().with(|s| s.background = Some(Color::hex(0x3a3a3a)));
                ui::render_to_png(
                    &ui::overlay(vec![background, view(&st)]),
                    1566,
                    840,
                    &out.join(format!(
                        "{name}_{}{}.png",
                        pos.as_str(),
                        if expanded { "_expanded" } else { "" }
                    )),
                )?;
            }
        }
    }
    // Keyboard navigation: 3rd row selected, then a row past the viewport
    // (the list scrolls to keep it visible).
    st.pos = BarPos::Left;
    for (sel, top, file) in [
        (2, 0, "launcher-keys.png"),
        (9, 3, "launcher-keys-scrolled.png"),
    ] {
        st.ui.insert(views::LAUNCHER_LIST.sel, sel);
        st.ui.insert(views::LAUNCHER_LIST.top, top);
        let background = ui::spacer().with(|s| s.background = Some(Color::hex(0x3a3a3a)));
        ui::render_to_png(
            &ui::overlay(vec![background, tools::app_launcher(&st)]),
            1566,
            840,
            &root.join("target").join(file),
        )?;
    }
    st.ui.clear();
    // Wallpaper grid: #5 selected (row 1, column 1), #7 still active.
    st.ui.insert(views::WALLPAPER_GRID.sel, 1);
    st.ui.insert(views::WALLPAPER_COL, 1);
    let background = ui::spacer().with(|s| s.background = Some(Color::hex(0x3a3a3a)));
    ui::render_to_png(
        &ui::overlay(vec![background, tools::wallpapers(&st)]),
        1566,
        840,
        &root.join("target").join("wallpaper-keys.png"),
    )?;
    st.ui.clear();
    ui::render_to_png(&bar::vertical(&st), 53, 840, &out.join("bar_left.png"))?;
    st.pos = BarPos::Top;
    ui::render_to_png(&bar::horizontal(&st), 1566, 35, &out.join("bar_top.png"))?;
    for name in ["apps", "clipboard", "wallpapers", "display", "keyboard"] {
        st.topics.remove(name);
    }
    for (name, view) in views {
        ui::render_to_png(
            &view(&st),
            1566,
            840,
            &out.join(format!("{name}_empty.png")),
        )?;
    }
    println!("Wrote previews to {}", out.display());
    Ok(())
}
