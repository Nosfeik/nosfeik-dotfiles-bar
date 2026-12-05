//! Demo fixtures at explicit device scale (the legacy shots ignore the env).
mod common;
use aylur_shell::ui::{render_to_png_scaled, scale::Scale};
use common::*;
fn main() -> Result<(), String> {
    let scale = Scale::new(std::env::var("AYLUR_SHELL_SCALE").unwrap_or_else(|_| "1.6".into()).parse().unwrap());
    let out = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/shots/scaled");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut demo = Demo::new(make_test_image(&out.join("cover.png")));
    demo.search = "o".into();
    demo.popup = true;
    for (name, el, w, h) in [
        ("vbar", demo.bar(), 69, 900), ("hbar", demo.hbar(), 1366, 35),
        ("panel", demo.panel(), 460, 760), ("launcher", demo.launcher(), 460, 420),
        ("osd", demo.osd(), 400, 200), ("popup", demo.popup(69.0), 640, 800),
    ] {
        render_to_png_scaled(el, w, h, scale, None, &out.join(format!("{name}.png")))?;
    }
    Ok(())
}
