//! Both bars rendered at one scale, stacked into a single PNG: the vertical
//! bar on the left, the horizontal bar to its right.
//!
//!     cargo run --release --example bar_scaled -- <out.png> [scale] [assets dir]
//!
//! The scale defaults to AYLUR_SHELL_SCALE / Xft.dpi (ui::scale::global) and
//! the assets dir to the repo's eww/assets.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use aylur_shell::bus::TOPICS;
use aylur_shell::ui::scale::{self, Scale};
use aylur_shell::ui::{render_to_png_scaled, Screen};
use aylur_shell::views::{bar, BarPos, State};
use image::{imageops, Rgba, RgbaImage};
use serde_json::Value;

const W: u32 = 1566;
const H: u32 = 840;
const V_W: u32 = 53;
const H_H: u32 = 35;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn state(pos: BarPos) -> State {
    let mut topics = HashMap::new();
    for name in TOPICS {
        let p = root().join(format!("reference/topics/{name}.json"));
        if let Some(v) = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
            topics.insert(*name, v);
        }
    }
    State {
        pos,
        screen: Screen { width: W, height: H },
        topics,
        open: HashSet::new(),
        launcher_query: String::new(),
        clipboard_query: String::new(),
        ui: HashMap::new(),
    }
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().ok_or("usage: bar_scaled <out.png> [scale] [assets dir]")?);
    let scale = match args.next() {
        Some(s) => Scale::new(s.parse().map_err(|_| format!("bad scale {s}"))?),
        None => scale::global(),
    };
    let assets = args.next().map(PathBuf::from).unwrap_or_else(|| root().join("../eww/assets"));
    std::env::set_var("AYLUR_SHELL_ASSETS", assets);

    let dir = out.parent().ok_or("bad output path")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let left = dir.join(".bar_scaled_left.png");
    let top = dir.join(".bar_scaled_top.png");
    render_to_png_scaled(bar::vertical(&state(BarPos::Left)), V_W, H, scale, None, &left)?;
    render_to_png_scaled(bar::horizontal(&state(BarPos::Top)), W, H_H, scale, None, &top)?;

    let open = |p: &PathBuf| image::open(p).map(|i| i.to_rgba8()).map_err(|e| e.to_string());
    let (l, t) = (open(&left)?, open(&top)?);
    let gap = 8;
    let mut canvas = RgbaImage::from_pixel(l.width() + gap + t.width(), l.height().max(t.height()), Rgba([40, 40, 48, 255]));
    imageops::overlay(&mut canvas, &l, 0, 0);
    imageops::overlay(&mut canvas, &t, (l.width() + gap) as i64, 0);
    canvas.save(&out).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(left);
    let _ = std::fs::remove_file(top);
    println!("wrote {} ({}x{}, scale {:?})", out.display(), canvas.width(), canvas.height(), scale);
    Ok(())
}
