//! Offscreen renders of the demo views into target/shots/*.png (no X needed).
//!
//!     cargo run --release --example shots

mod common;

use std::path::PathBuf;
use std::time::Instant;

use aylur_shell::ui::{render_to_png, render_to_png_at};
use common::*;

fn main() -> Result<(), String> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/shots");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let img = make_test_image(&out.join("test-cover.png"));
    let mut demo = Demo::new(img);
    demo.search = "o".into();

    let t = Instant::now();
    render_to_png(&demo.bar(), 69, 900, &out.join("vbar.png"))?;
    println!("vbar.png       {:?} (first frame, loads fonts)", t.elapsed());

    let t = Instant::now();
    render_to_png(&demo.bar(), 69, 900, &out.join("vbar.png"))?;
    println!("vbar.png       {:?} (cached)", t.elapsed());

    // pointer over the launcher button: hover style
    render_to_png_at(&demo.bar(), 69, 900, Some((34.0, 25.0)), &out.join("vbar-hover.png"))?;
    render_to_png(&demo.hbar(), 1366, 35, &out.join("hbar.png"))?;
    let t = Instant::now();
    render_to_png(&demo.panel(), 460, 760, &out.join("panel.png"))?;
    println!("panel.png      {:?}", t.elapsed());
    render_to_png(&demo.launcher(), 460, 420, &out.join("launcher.png"))?;
    render_to_png(&demo.osd(), 400, 200, &out.join("osd.png"))?;
    demo.popup = true;
    render_to_png(&demo.popup(69.0), 640, 800, &out.join("popup.png"))?;
    println!("wrote PNGs to {}", out.display());
    Ok(())
}
