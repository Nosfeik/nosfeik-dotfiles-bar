//! Shared demo views for `demo` (X11) and `shots` (PNG). They use every
//! element kind with Aylur's palette and measures (src/theme.rs).

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use aylur_shell::ui::*;

pub const FG: Color = Color::hex(0xeeeeee);
pub const BG: Color = Color::hex(0x171717);
pub const ACCENT: Color = Color::hex(0x51a4e7);
pub const RED: Color = Color::hex(0xe67090);
pub const GREEN: Color = Color::hex(0x43c383);
pub const YELLOW: Color = Color::hex(0xd8e77b);
pub const MAGENTA: Color = Color::hex(0x9077e7);
pub const RADII: f32 = 13.0;
pub const POPOVER_RADIUS: f32 = 13.0 * 1.8;

pub fn widget_bg() -> Color {
    FG.transparentize(0.94)
}
pub fn button_bg() -> Color {
    FG.transparentize(0.92)
}
pub fn hover_bg() -> Color {
    FG.transparentize(0.84)
}

fn border_shadow(c: Color) -> Shadow {
    Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: c, inset: true }
}

/// `@include button` (hover / active states).
pub fn button<M: Clone>(child: Element<M>, msg: M) -> Element<M> {
    // A GTK button is a bin: its child gets the whole allocation.
    row(vec![child.expand(true)])
        .with(|s| {
            s.background = Some(button_bg());
            s.radius = Radius::all(RADII);
            s.color = Some(FG);
            s.shadows = vec![border_shadow(Color::rgba(255, 255, 255, 1))];
        })
        .hover(Style { background: Some(hover_bg()), ..Style::new() })
        .pressed(Style { background: Some(ACCENT), color: Some(BG), ..Style::new() })
        .on_click(msg)
}

/// `@include floating_widget`
pub fn floating<M>(child: Element<M>) -> Element<M> {
    child.with(|s| {
        s.background = Some(BG);
        s.color = Some(FG);
        s.radius = Radius::all(POPOVER_RADIUS);
        s.margin = Edges::all(12.0);
        s.padding = Edges::all(14.0);
        s.shadows = vec![
            Shadow { x: 0.0, y: 0.0, blur: 5.0, spread: 0.0, color: Color::rgba(0, 0, 0, 153), inset: false },
            border_shadow(Color::rgba(255, 255, 255, 5)),
        ];
    })
}

#[derive(Clone, Debug)]
pub enum Msg {
    Workspace(u32),
    TogglePopup,
    ToggleDialog,
    Volume(f32),
    Brightness(f32),
    Search(String),
    Submit,
    Hover(bool),
    Scroll(ScrollDir),
    Close,
    Spawn(String),
}

pub struct Demo {
    pub workspace: u32,
    pub popup: bool,
    pub dialog: bool,
    pub volume: f32,
    pub brightness: f32,
    pub search: String,
    pub cpu: f32,
    pub ram: f32,
    pub hour: String,
    pub minutes: String,
    pub hovered: bool,
    pub image: PathBuf,
    pub log: Vec<String>,
}

impl Demo {
    pub fn new(image: PathBuf) -> Self {
        Self {
            workspace: 1,
            popup: false,
            dialog: false,
            volume: 0.6,
            brightness: 0.35,
            search: String::new(),
            cpu: 0.42,
            ram: 0.71,
            hour: "13".into(),
            minutes: "37".into(),
            hovered: false,
            image,
            log: Vec::new(),
        }
    }

    pub fn update(&mut self, m: Msg) {
        self.log.push(format!("{m:?}"));
        match m {
            Msg::Workspace(n) => self.workspace = n,
            Msg::TogglePopup => self.popup = !self.popup,
            Msg::ToggleDialog => self.dialog = !self.dialog,
            Msg::Volume(v) => self.volume = v,
            Msg::Brightness(v) => self.brightness = v,
            Msg::Search(s) => self.search = s,
            Msg::Submit => self.search.clear(),
            Msg::Hover(h) => self.hovered = h,
            Msg::Scroll(d) => {
                let n = if d == ScrollDir::Up { self.workspace.saturating_sub(1).max(1) } else { (self.workspace + 1).min(5) };
                self.workspace = n;
            }
            Msg::Close => {
                self.popup = false;
                self.dialog = false;
            }
            Msg::Spawn(_) => {}
        }
    }

    fn icon_label(t: &str, size: f32) -> Element<Msg> {
        text(t).with(|s| s.font_size = Some(size))
    }

    fn separator(&self) -> Element<Msg> {
        let dot = || {
            row::<Msg>(vec![]).with(|s| {
                s.min_width = Some(4.0);
                s.min_height = Some(4.0);
                s.radius = Radius::all(2.0);
                s.background = Some(FG.transparentize(0.8));
            })
            .halign(Align::Center)
        };
        flex(Direction::Column, 4.0, false, vec![dot(), dot()]).with(|s| s.padding = Edges::vh(4.0, 0.0)).halign(Align::Center)
    }

    pub fn bar(&self) -> Element<Msg> {
        let launcher = button(Self::icon_label("\u{f327}", 20.0).with(|s| s.padding = Edges::vh(8.0, 0.0)), Msg::TogglePopup);
        let workspaces: Vec<Element<Msg>> = (1..=5)
            .map(|n| {
                let active = n == self.workspace;
                let glyph = if active { "\u{f192}" } else if n % 2 == 0 { "\u{f111}" } else { "\u{f10c}" };
                text(glyph)
                    .with(|s| {
                        s.padding = Edges::vh(3.0, 0.0);
                        s.color = Some(if active { ACCENT } else { FG.transparentize(0.3) });
                    })
                    .hover(Style { color: Some(ACCENT.transparentize(0.3)), ..Style::new() })
                    .on_click(Msg::Workspace(n))
            })
            .collect();
        let ws = column(workspaces)
            .with(|s| {
                s.background = Some(widget_bg());
                s.radius = Radius::all(RADII);
                s.padding = Edges::vh(6.0, 0.0);
            })
            .on_scroll(Msg::Scroll);
        let mode = rotated_text("resize", 90.0).with(|s| {
            s.background = Some(ACCENT);
            s.color = Some(BG);
            s.radius = Radius::all(RADII);
            s.padding = Edges::vh(8.0, 4.0);
            s.font_weight = Some(FontWeight::Bold);
        });
        let top = flex(Direction::Column, 8.0, false, vec![launcher, ws, mode]).valign(Align::Start);
        let clock = button(
            column(vec![
                text(&self.hour).with(|s| {
                    s.font_weight = Some(FontWeight::Bold);
                    s.font_size = Some(16.0);
                }),
                self.separator(),
                text(&self.minutes).with(|s| s.font_size = Some(16.0)),
            ])
            .with(|s| s.padding = Edges::vh(8.0, 0.0)),
            Msg::ToggleDialog,
        );
        let ring_cpu = ring(
            self.cpu,
            4.0,
            FG.transparentize(0.9),
            ACCENT,
            Some(text("\u{f4bc}").with(|s| s.font_size = Some(12.0))),
        )
        .with(|s| s.min_width = Some(36.0))
        .halign(Align::Center);
        let ring_ram = ring(self.ram, 4.0, FG.transparentize(0.9), MAGENTA, Some(text("\u{efc5}").with(|s| s.font_size = Some(12.0))))
            .halign(Align::Center);
        let center = flex(Direction::Column, 8.0, false, vec![clock, ring_cpu, ring_ram]);
        let vol = slider(self.volume, Direction::Column, button_bg(), ACCENT, 6.0, Msg::Volume)
            .with(|s| s.min_height = Some(80.0))
            .halign(Align::Center)
            .hover(Style { background: Some(hover_bg()), ..Style::new() });
        let sys = column(vec![
            vol,
            text(if self.volume > 0.5 { "\u{f057e}" } else { "\u{f0580}" }).with(|s| s.padding = Edges::vh(6.0, 0.0)),
            progress(self.brightness, Direction::Row, button_bg(), YELLOW, 4.0).with(|s| s.margin = Edges::vh(4.0, 12.0)),
            icon("org.gnome.Console", 24.0).with(|s| s.padding = Edges::all(4.0)).on_click(Msg::Spawn("true".into())),
        ])
        .with(|s| {
            s.background = Some(widget_bg());
            s.radius = Radius::all(RADII);
            s.padding = Edges::vh(8.0, 0.0);
        });
        let power = button(Self::icon_label("\u{f0425}", 18.0).with(|s| {
            s.padding = Edges::vh(10.0, 0.0);
            s.color = Some(RED);
        }), Msg::Close)
        .on_hover(Msg::Hover);
        let bottom = flex(Direction::Column, 8.0, false, vec![sys, power]).valign(Align::End);
        center_box(Direction::Column, Some(top), Some(center), Some(bottom)).with(|s| {
            s.background = Some(BG);
            s.padding = Edges::all(8.0);
            s.color = Some(FG);
        })
    }

    pub fn hbar(&self) -> Element<Msg> {
        let ws: Vec<Element<Msg>> = (1..=5)
            .map(|n| {
                text(if n == self.workspace { "\u{f192}" } else { "\u{f10c}" })
                    .with(|s| {
                        s.padding = Edges::vh(0.0, 4.0);
                        s.color = Some(if n == self.workspace { ACCENT } else { FG });
                    })
                    .on_click(Msg::Workspace(n))
            })
            .collect();
        let left = row(vec![
            button(text("\u{f327}").with(|s| s.padding = Edges::vh(0.0, 10.0)), Msg::TogglePopup),
            row(ws).with(|s| {
                s.background = Some(widget_bg());
                s.radius = Radius::all(RADII);
                s.padding = Edges::vh(0.0, 6.0);
                s.margin = Edges::trbl(0.0, 0.0, 0.0, 6.0);
            }),
        ]);
        let clock = button(text(format!("{}:{}", self.hour, self.minutes)).with(|s| s.padding = Edges::vh(0.0, 12.0)), Msg::ToggleDialog);
        let right = flex(
            Direction::Row,
            6.0,
            false,
            vec![
                slider(self.volume, Direction::Row, button_bg(), ACCENT, 6.0, Msg::Volume).with(|s| s.min_width = Some(80.0)),
                text("\u{f057e}"),
                button(text("\u{f0425}").with(|s| {
                    s.padding = Edges::vh(0.0, 10.0);
                    s.color = Some(RED);
                }), Msg::Close),
            ],
        );
        center_box(Direction::Row, Some(left), Some(clock), Some(right)).with(|s| {
            s.background = Some(BG);
            s.padding = Edges::all(4.0);
        })
    }

    fn notification(&self, title: &str, body: &str, app_icon: &str) -> Element<Msg> {
        row(vec![
            icon(app_icon, 40.0).valign(Align::Start).with(|s| s.margin = Edges::trbl(0.0, 10.0, 0.0, 0.0)),
            column(vec![
                text_with(title, Ellipsize::End, false, None)
                    .halign(Align::Start)
                    .with(|s| s.font_weight = Some(FontWeight::Bold)),
                text_with(body, Ellipsize::None, true, None).halign(Align::Start).with(|s| s.color = Some(FG.transparentize(0.2))),
            ])
            .expand(true),
        ])
        .with(|s| {
            s.background = Some(widget_bg());
            s.radius = Radius::all(RADII);
            s.padding = Edges::all(10.0);
        })
    }

    /// Quick-settings-like popup panel (content only, ~380 px wide).
    pub fn panel(&self) -> Element<Msg> {
        let header = row(vec![
            image(&self.image, true)
                .with(|s| {
                    s.width = Some(64.0);
                    s.height = Some(64.0);
                    s.radius = Radius::all(RADII);
                })
                .valign(Align::Center),
            column(vec![
                text_with("A track title that is a bit too long to fit", Ellipsize::End, false, None)
                    .halign(Align::Start)
                    .with(|s| {
                        s.font_size = Some(16.0);
                        s.font_weight = Some(FontWeight::Bold);
                    }),
                text_with("Some Artist — Some Album", Ellipsize::Middle, false, Some(18)).halign(Align::Start),
                progress(0.4, Direction::Row, button_bg(), FG, 4.0).with(|s| s.margin = Edges::vh(6.0, 0.0)),
            ])
            .with(|s| s.margin = Edges::trbl(0.0, 0.0, 0.0, 12.0))
            .valign(Align::Center)
            .expand(true),
        ]);
        let sliders = column(vec![
            row(vec![
                text("\u{f057e}").with(|s| s.min_width = Some(24.0)),
                slider(self.volume, Direction::Row, button_bg(), ACCENT, 8.0, Msg::Volume)
                    .expand(true)
                    .with(|s| s.margin = Edges::vh(0.0, 8.0)),
                text(format!("{:.0}%", self.volume * 100.0)).with(|s| {
                    s.font = Some(Font::Mono);
                    s.min_width = Some(36.0);
                }),
            ]),
            row(vec![
                text("\u{f00df}").with(|s| s.min_width = Some(24.0)),
                Element::new(Kind::Slider {
                    value: self.brightness,
                    dir: Direction::Row,
                    on_change: Some(std::sync::Arc::new(Msg::Brightness)),
                    track: button_bg(),
                    fill: YELLOW,
                    knob: Some(FG),
                    thickness: 6.0,
                })
                .expand(true)
                .with(|s| s.margin = Edges::vh(0.0, 8.0)),
                text(format!("{:.0}%", self.brightness * 100.0)).with(|s| {
                    s.font = Some(Font::Mono);
                    s.min_width = Some(36.0);
                }),
            ]),
        ])
        .spacing(10.0)
        .with(|s| {
            s.background = Some(widget_bg());
            s.radius = Radius::all(RADII);
            s.padding = Edges::all(12.0);
        });
        let toggles = flex(
            Direction::Row,
            8.0,
            true,
            ["\u{f05a9}  Wi-Fi", "\u{f00af}  BT", "\u{f0599}  DND"]
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let b = button(text(*t).with(|s| s.padding = Edges::vh(10.0, 0.0)), Msg::Spawn(format!("toggle {i}")));
                    if i == 0 {
                        b.with(|s| {
                            s.background = Some(ACCENT);
                            s.color = Some(BG);
                        })
                    } else {
                        b
                    }
                })
                .collect(),
        );
        let notes = scroll(
            "notes",
            column(vec![
                self.notification("Firefox", "Download finished: kali-linux-2026.4-installer-amd64.iso has been saved.", "org.gnome.Console"),
                self.notification("htop", "A process is using 98% of a CPU core for a long time.", "htop"),
                self.notification("Calendar", "Meeting with the AppSec team in 10 minutes.", "org.gnome.Calendar"),
                self.notification("Missing icon", "This app icon does not exist, nothing is drawn.", "no-such-icon"),
            ])
            .spacing(8.0),
        )
        .with(|s| s.max_height = Some(220.0));
        let rings = flex(
            Direction::Row,
            0.0,
            true,
            vec![
                ring(self.cpu, 6.0, button_bg(), ACCENT, Some(text("CPU").with(|s| s.font_size = Some(11.0))))
                    .with(|s| s.min_width = Some(56.0))
                    .halign(Align::Center),
                ring(self.ram, 6.0, button_bg(), MAGENTA, Some(text("RAM").with(|s| s.font_size = Some(11.0)))).halign(Align::Center),
                ring(0.93, 6.0, button_bg(), RED, Some(text("DSK").with(|s| s.font_size = Some(11.0)))).halign(Align::Center),
                ring(0.12, 6.0, button_bg(), GREEN, None).with(|s| s.min_width = Some(56.0)).halign(Align::Center),
            ],
        );
        floating(column(vec![header, sliders, toggles, rings, notes]).spacing(12.0).with(|s| s.width = Some(400.0)))
            .halign(Align::Start)
            .valign(Align::Start)
    }

    /// Full-screen transparent overlay with the panel next to a left bar.
    pub fn popup(&self, bar: f32) -> Element<Msg> {
        overlay(vec![self.panel().with(|s| s.margin = Edges::trbl(12.0, 12.0, 12.0, bar + 12.0))])
    }

    /// Launcher-like dialog with an Input first (focus) and results.
    pub fn launcher(&self) -> Element<Msg> {
        let apps = ["org.gnome.Console", "htop", "org.kde.dolphin", "org.gnome.Calculator", "org.gnome.Loupe"];
        let names = ["Console", "htop", "Dolphin", "Calculator", "Image Viewer"];
        let q = self.search.to_lowercase();
        let rows: Vec<Element<Msg>> = apps
            .iter()
            .zip(names)
            .filter(|(_, n)| n.to_lowercase().contains(&q))
            .map(|(a, n)| {
                button(
                    row(vec![icon(*a, 32.0), text(n).halign(Align::Start).with(|s| s.margin = Edges::trbl(0.0, 0.0, 0.0, 10.0))])
                        .with(|s| s.padding = Edges::all(6.0)),
                    Msg::Spawn(n.to_string()),
                )
                .with(|s| {
                    s.background = None;
                    s.shadows.clear();
                })
            })
            .collect();
        floating(
            column(vec![
                input("search", self.search.clone(), "Search apps…", Msg::Search, Some(Msg::Submit)).with(|s| {
                    s.background = Some(widget_bg());
                    s.radius = Radius::all(RADII);
                    s.padding = Edges::vh(10.0, 14.0);
                    s.font_size = Some(16.0);
                    s.shadows = vec![border_shadow(ACCENT)];
                }),
                column(rows).spacing(4.0),
            ])
            .spacing(12.0),
        )
    }

    /// OSD: icon + progress, click-through.
    pub fn osd(&self) -> Element<Msg> {
        let osd = row(vec![
            text("\u{f057e}").with(|s| {
                s.font_size = Some(20.0);
                s.margin = Edges::trbl(0.0, 12.0, 0.0, 0.0);
            }),
            progress(self.volume, Direction::Row, button_bg(), ACCENT, 8.0).with(|s| s.min_width = Some(160.0)).expand(true),
        ])
        .with(|s| {
            s.background = Some(BG.alpha(0.9));
            s.radius = Radius::all(POPOVER_RADIUS);
            s.padding = Edges::vh(14.0, 18.0);
            s.color = Some(FG);
            s.text_shadow = Some(Shadow { x: 2.0, y: 2.0, blur: 2.0, spread: 0.0, color: Color::rgba(0, 0, 0, 128), inset: false });
            s.opacity = 0.95;
        })
        .halign(Align::Center)
        .valign(Align::End)
        .with(|s| s.margin = Edges::trbl(0.0, 0.0, 80.0, 0.0));
        overlay(vec![osd])
    }
}

/// Write a gradient test image (album art / wallpaper stand-in).
pub fn make_test_image(path: &Path) -> PathBuf {
    if !path.exists() {
        let (w, h) = (320u32, 200u32);
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            let r = (x * 255 / w) as u8;
            let g = (y * 255 / h) as u8;
            let b = 200 - ((x + y) * 100 / (w + h)) as u8;
            image::Rgb([r, g, b])
        });
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        img.save(path).expect("write test image");
    }
    path.to_owned()
}
