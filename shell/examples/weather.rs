//! Calendar popup with the weather card, offscreen at 1x and 1.6x.
//!
//!     cargo run --release --example weather
//!
//! Writes `target/shots/weather/calendar_<pos>_<variant>_<scale>.png` for a
//! clear night (reference/topics/weather.json), a rainy day, a long
//! description and no data (card hidden), plus the parsed sample topic.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use aylur_shell::bus::TOPICS;
use aylur_shell::services::weather;
use aylur_shell::ui::{render_to_png_scaled, scale::Scale, Screen};
use aylur_shell::views::{popups, BarPos, State};
use serde_json::Value;

const W: u32 = 1566;
const H: u32 = 840;

fn main() -> Result<(), String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    std::env::set_var("AYLUR_SHELL_ASSETS", root.join("../eww/assets"));
    let out = root.join("target/shots/weather");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut topics: HashMap<&'static str, Value> = TOPICS
        .iter()
        .filter_map(|name| {
            let s =
                std::fs::read_to_string(root.join(format!("reference/topics/{name}.json"))).ok()?;
            Some((*name, serde_json::from_str(&s).ok()?))
        })
        .collect();
    let night = topics
        .get("weather")
        .cloned()
        .ok_or("reference/topics/weather.json missing")?;

    // An Open-Meteo body through the real parser.
    let body = r#"{"current":{"time":"2026-12-04T13:00","interval":900,"temperature_2m":21.4,
        "apparent_temperature":20.6,"weather_code":63,"is_day":1}}"#;
    let rain = weather::topic(
        &weather::parse(body).ok_or("sample did not parse")?,
        1_796_407_200,
    );
    std::fs::write(out.join("rain.json"), rain.to_string()).map_err(|e| e.to_string())?;
    let storm = weather::topic(
        &weather::Current {
            temperature: 8.0,
            apparent: 4.6,
            code: 99,
            is_day: true,
        },
        1_796_407_200,
    );

    let variants = [
        ("night", night),
        ("rain", rain),
        ("storm", storm),
        ("none", Value::Null),
    ];
    for scale in [1.0, 1.6] {
        for pos in [BarPos::Left, BarPos::Top] {
            for (name, w) in &variants {
                topics.insert("weather", w.clone());
                let st = State {
                    pos,
                    screen: Screen {
                        width: W,
                        height: H,
                    },
                    topics: topics.clone(),
                    open: HashSet::new(),
                    launcher_query: String::new(),
                    clipboard_query: String::new(),
                    ui: HashMap::new(),
                };
                let file = out.join(format!("calendar_{}_{name}_{scale}x.png", pos.as_str()));
                render_to_png_scaled(popups::calendar(&st), W, H, Scale::new(scale), None, &file)?;
            }
        }
    }
    println!("wrote PNGs to {}", out.display());
    Ok(())
}
