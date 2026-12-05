//! Reproducible battery injection, no X server or physical battery required.
//! cargo run --release --example battery_shots
use aylur_shell::bus::TOPICS;
use aylur_shell::ui::{render_to_png, Screen};
use aylur_shell::views::{bar, popups, BarPos, State};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

fn main() -> Result<(), String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("target/battery-shots");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let topics = TOPICS
        .iter()
        .filter_map(|name| {
            let data =
                std::fs::read_to_string(root.join(format!("reference/topics/{name}.json"))).ok()?;
            Some((*name, serde_json::from_str::<Value>(&data).ok()?))
        })
        .collect();
    let mut st = State {
        pos: BarPos::Left,
        screen: Screen {
            width: 1566,
            height: 840,
        },
        topics,
        open: HashSet::new(),
        launcher_query: String::new(),
        clipboard_query: String::new(),
        ui: HashMap::new(),
    };
    st.topics.get_mut("sys").expect("reference sys topic")["battery"] = Value::Null;
    for pos in [BarPos::Left, BarPos::Top] {
        st.pos = pos;
        let side = if pos == BarPos::Left { "left" } else { "top" };
        let (el, w, h) = if pos == BarPos::Left {
            (bar::vertical(&st), 53, 840)
        } else {
            (bar::horizontal(&st), 1566, 35)
        };
        render_to_png(&el, w, h, &out.join(format!("vm_bar_{side}.png")))?;
        render_to_png(
            &popups::calendar(&st),
            1566,
            840,
            &out.join(format!("vm_calendar_{side}.png")),
        )?;
    }
    for (name, percent, status, on_ac, seconds) in [
        ("80_not_charging", 80, "Not charging", true, None),
        ("15_discharging", 15, "Discharging", false, Some(5400)),
        ("50_charging", 50, "Charging", true, Some(3600)),
    ] {
        let battery = json!({"name":"BAT1","percent":percent,"status":status,"on_ac":on_ac,"seconds_remaining":seconds});
        st.topics.get_mut("sys").expect("reference sys topic")["battery"] = battery.clone();
        std::fs::write(out.join(format!("{name}.json")), battery.to_string())
            .map_err(|e| e.to_string())?;
        for pos in [BarPos::Left, BarPos::Top] {
            st.pos = pos;
            let side = if pos == BarPos::Left { "left" } else { "top" };
            let (el, w, h) = if pos == BarPos::Left {
                (bar::vertical(&st), 53, 840)
            } else {
                (bar::horizontal(&st), 1566, 35)
            };
            render_to_png(&el, w, h, &out.join(format!("bar_{side}_{name}.png")))?;
            render_to_png(
                &popups::calendar(&st),
                1566,
                840,
                &out.join(format!("calendar_{side}_{name}.png")),
            )?;
        }
    }
    println!("wrote {}", out.display());
    Ok(())
}
