//! Engine regression gallery. Default: target/shots/engine_fixes.png.
//! `--live`: an X11 window for testing delayed tooltips and dismissal.
use aylur_shell::ui::*;
use std::path::PathBuf;

struct Gallery;

fn view() -> Element<()> {
    let ink = row(vec![text("\u{f327}").with(|s| s.font_size = Some(36.0)), text("Advance-aligned Nerd Font ink")])
        .spacing(28.0);
    let border = text("Bottom border · hover for tooltip")
        .with(|s| {
            s.padding = Edges::all(8.4);
            s.border_sides = Some(Edges::trbl(0.0, 0.0, 2.0, 0.0));
            s.border_color = Some(Color::hex(0x51a4e7));
        })
        .on_click(())
        .tooltip("Aylur tooltip: 600 ms hover; click or leave to hide");
    let mut children = vec![ink, border];
    for value in [0.0, 0.4, 1.0] {
        children.push(
            progress(value, Direction::Row, Color::hex(0x333333), Color::hex(0x51a4e7), 14.0)
                .with(|s| s.height = Some(20.0)),
        );
    }
    let image = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../eww/assets/wallpapers/1.jpeg");
    children.push(
        row(vec![image_element(image), text("Rounded image clipping").tooltip("Nested label tooltip")]).spacing(16.0),
    );
    column(children).spacing(12.0).with(|s| {
        s.padding = Edges::all(20.8);
        s.background = Some(Color::hex(0x171717));
    })
}

fn image_element(path: PathBuf) -> Element<()> {
    image(path, true)
        .with(|s| {
            s.width = Some(192.0);
            s.height = Some(108.0);
            s.radius = Radius::all(13.0);
        })
        .halign(Align::Start)
}

impl App for Gallery {
    type Msg = ();
    fn windows(&self) -> Vec<WindowSpec> {
        vec![WindowSpec {
            name: "engine-fixes".into(),
            kind: WindowKind::Overlay {
                rect: Some(Rect { x: 0, y: 0, w: 560, h: 380 }),
                close_on_outside: false,
                click_through: false,
            },
        }]
    }
    fn view(&self, _: &str, _: Screen) -> Element<()> {
        view()
    }
    fn update(&mut self, _: ()) -> Vec<Effect> {
        vec![]
    }
    fn on_topic(&mut self, _: &str, _: &serde_json::Value) -> Vec<String> {
        vec![]
    }
    fn on_command(&mut self, _: &[String]) -> (Result<(), String>, Vec<Effect>) {
        (Ok(()), vec![Effect::Quit])
    }
    fn on_outside_click(&mut self, _: &str) -> Vec<Effect> {
        vec![]
    }
    fn on_key(&mut self, _: &str, _: KeyPress) -> Vec<Effect> {
        vec![]
    }
}

fn main() -> Result<(), String> {
    if std::env::args().any(|a| a == "--live") {
        run(Gallery)
    } else {
        render_to_png(
            &view(),
            560,
            380,
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/shots/engine_fixes.png"),
        )
    }
}
