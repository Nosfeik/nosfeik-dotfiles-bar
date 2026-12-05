//! Text shaping (cosmic-text) and rasterisation into small cached pixmaps.

use std::collections::HashMap;

use cosmic_text::{
    Attrs, Buffer, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping, SwashCache,
    SwashContent, Weight, Wrap,
};
use tiny_skia::Pixmap;

use super::element::{Color, Ellipsize, Font, FontWeight};

/// Transparent guard outside the measured ink bounds (plus blur support).
pub const PAD: i32 = 3;

pub fn family_name(f: Font) -> &'static str {
    match f {
        Font::Sans => "Ubuntu Nerd Font",
        Font::Mono => "Mononoki Nerd Font",
        Font::Icons => "Phosphor-Bold",
    }
}

/// Everything that determines the shape of a piece of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSpec<'a> {
    pub text: &'a str,
    pub font: Font,
    pub size: f32,
    pub weight: FontWeight,
    pub wrap: bool,
    pub ellipsize: Ellipsize,
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
struct TextKey {
    text: String,
    font: u8,
    size: u32,
    bold: bool,
    wrap: bool,
    ellipsize: u8,
    /// Width limit in 1/4 px, None = unlimited.
    max_w: Option<u32>,
}

struct Shaped {
    w: f32,
    h: f32,
    buffer: Buffer,
    ink: (i32, i32, i32, i32),
    /// Rendered pixmaps by (color, blur radius).
    pixmaps: Vec<((Color, u32), Raster)>,
    used: u64,
}

/// Raster origin relative to the logical advance box, independent of ink bounds.
pub struct Raster {
    pub pixmap: Pixmap,
    pub x: i32,
    pub y: i32,
}

pub struct TextEngine {
    fonts: FontSystem,
    fallback_loaded: bool,
    swash: SwashCache,
    cache: HashMap<TextKey, Shaped>,
    lookup: TextKey,
    frame: u64,
    metrics: HashMap<(u8, u32, bool), f32>,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Find the two bundled Nerd Font families without a fontconfig subprocess.
/// Unusual filenames/install locations retain fontconfig discovery as fallback.
fn primary_fonts() -> FontSystem {
    use std::path::PathBuf;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let mut stack = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
        home.join(".fonts"),
        data.join("fonts"),
    ];
    let mut paths: [Vec<PathBuf>; 3] = Default::default();
    let mut visited = std::collections::HashSet::new();
    while let Some(dir) = stack.pop() {
        let Ok(real) = std::fs::canonicalize(&dir) else {
            continue;
        };
        if !visited.insert(real) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
                stack.push(path);
            } else {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name == "phosphor-bold.ttf" {
                    paths[2].push(path);
                    continue;
                }
                let family = if name.starts_with("ubuntu") {
                    0
                } else if name.starts_with("mononoki") {
                    1
                } else {
                    continue;
                };
                let compact: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                if name.contains("nerd")
                    && ![
                        "ubuntumono",
                        "ubuntusans",
                        "ubuntunerdfontmono",
                        "ubuntunerdfontpropo",
                        "mononokinerdfontmono",
                        "mononokinerdfontpropo",
                    ]
                    .iter()
                    .any(|prefix| compact.starts_with(prefix))
                {
                    paths[family].push(path);
                }
            }
        }
    }
    let mut db = cosmic_text::fontdb::Database::new();
    for (family, mut paths) in [family_name(Font::Sans), family_name(Font::Mono), family_name(Font::Icons)]
        .into_iter()
        .zip(paths)
    {
        paths.sort();
        paths.dedup();
        for path in paths {
            let _ = db.load_font_file(path);
        }
        if db
            .query(&cosmic_text::fontdb::Query {
                families: &[Family::Name(family)],
                ..Default::default()
            })
            .is_none()
        {
            if let Ok(out) = std::process::Command::new("fc-list")
                .args([family, "-f", "%{file}\n"])
                .output()
            {
                let mut paths: Vec<_> = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::to_owned)
                    .collect();
                paths.sort();
                paths.dedup();
                for path in paths {
                    let _ = db.load_font_file(path);
                }
            }
        }
    }
    // A font collection can contain unrelated faces alongside a requested family.
    let unrelated: Vec<_> =
        db.faces()
            .filter(|face| {
                !face.families.iter().any(|(name, _)| {
                    name == family_name(Font::Sans)
                        || name == family_name(Font::Mono)
                        || name == family_name(Font::Icons)
                })
            })
            .map(|face| face.id)
            .collect();
    for id in unrelated {
        db.remove_face(id);
    }
    db.set_monospace_family("Noto Sans Mono");
    db.set_sans_serif_family("Open Sans");
    db.set_serif_family("DejaVu Serif");
    // Match cosmic-text's sys-locale Unix precedence and BCP47 normalization.
    let locale = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok().filter(|s| !s.is_empty()))
        .map(|s| {
            s.split(':')
                .next()
                .unwrap_or("")
                .chars()
                .take_while(|c| *c != '.' && *c != '@')
                .map(|c| if c == '_' { '-' } else { c })
                .collect()
        })
        .unwrap_or_else(|| "en-US".into());
    FontSystem::new_with_locale_and_db(locale, db)
}

fn load_fallback(fonts: &mut FontSystem) {
    let placeholder =
        FontSystem::new_with_locale_and_db(String::new(), cosmic_text::fontdb::Database::new());
    let previous = std::mem::replace(fonts, placeholder);
    let (locale, mut db) = previous.into_locale_and_db();
    db.load_system_fonts();
    *fonts = FontSystem::new_with_locale_and_db(locale, db);
}

impl TextEngine {
    pub fn new() -> Self {
        Self {
            fonts: primary_fonts(),
            fallback_loaded: false,
            swash: SwashCache::new(),
            cache: HashMap::new(),
            lookup: TextKey::default(),
            frame: 0,
            metrics: HashMap::new(),
        }
    }

    pub fn line_height(&mut self, spec: &TextSpec) -> f32 {
        let key = (
            spec.font as u8,
            spec.size.to_bits(),
            spec.weight == FontWeight::Bold,
        );
        if let Some(height) = self.metrics.get(&key) {
            return *height;
        }
        let weight = if spec.weight == FontWeight::Bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        };
        let primary = self.fonts.db().query(&cosmic_text::fontdb::Query {
            families: &[Family::Name(family_name(spec.font))],
            weight,
            ..Default::default()
        });
        if !self.fallback_loaded
            && primary
                .and_then(|id| self.fonts.db().face(id))
                .is_none_or(|face| face.weight != weight)
        {
            load_fallback(&mut self.fonts);
            self.fallback_loaded = true;
        }
        let families = [Family::Name(family_name(spec.font)), Family::SansSerif];
        let id = self.fonts.db().query(&cosmic_text::fontdb::Query {
            families: &families,
            weight,
            ..Default::default()
        });
        let height = id.and_then(|id| self.fonts.get_font(id, weight)).map_or(
            spec.size.ceil().max(1.0),
            |font| {
                let m = font.metrics();
                // Pango pixel extents round ascent and descent separately. Rounding
                // their sum loses a pixel at sizes such as Ubuntu 18.2px.
                ((m.ascent * spec.size / m.units_per_em as f32).ceil()
                    + (-m.descent * spec.size / m.units_per_em as f32).ceil()
                    + (m.leading.max(0.0) * spec.size / m.units_per_em as f32).ceil())
                .max(1.0)
            },
        );
        self.metrics.insert(key, height);
        height
    }

    fn key(spec: &TextSpec, max_w: Option<f32>, mut text: String) -> TextKey {
        text.clear();
        text.push_str(spec.text);
        TextKey {
            text,
            font: spec.font as u8,
            size: spec.size.to_bits(),
            bold: spec.weight == FontWeight::Bold,
            wrap: spec.wrap,
            ellipsize: spec.ellipsize as u8,
            max_w: max_w.map(|w| (w.max(0.0) * 4.0).floor() as u32),
        }
    }

    fn shape(&mut self, spec: &TextSpec, max_w: Option<f32>) -> &mut Shaped {
        self.lookup = Self::key(spec, max_w, std::mem::take(&mut self.lookup.text));
        let frame = self.frame;
        let height = self.line_height(spec);
        let fonts = &mut self.fonts;
        let swash = &mut self.swash;
        let fallback_loaded = &mut self.fallback_loaded;
        let entry = if self.cache.contains_key(&self.lookup) {
            self.cache.get_mut(&self.lookup).expect("cached shape")
        } else {
            self.cache
                .entry(self.lookup.clone())
                .or_insert_with_key(|key| {
                    let metrics = Metrics::new(spec.size, height);
                    let mut buffer = Buffer::new_empty(metrics);
                    buffer.set_wrap(if spec.wrap {
                        Wrap::WordOrGlyph
                    } else {
                        Wrap::None
                    });
                    buffer.set_ellipsize(match spec.ellipsize {
                        Ellipsize::None => cosmic_text::Ellipsize::None,
                        Ellipsize::End => {
                            cosmic_text::Ellipsize::End(EllipsizeHeightLimit::Lines(1))
                        }
                        Ellipsize::Middle => {
                            cosmic_text::Ellipsize::Middle(EllipsizeHeightLimit::Lines(1))
                        }
                    });
                    buffer.set_size(key.max_w.map(|w| w as f32 / 4.0), None);
                    let attrs = Attrs::new()
                        .family(Family::Name(family_name(spec.font)))
                        .weight(if key.bold {
                            Weight::BOLD
                        } else {
                            Weight::NORMAL
                        });
                    buffer.set_text(spec.text, &attrs, Shaping::Advanced, None);
                    buffer.shape_until_scroll(fonts, false);
                    if !*fallback_loaded
                        && buffer
                            .layout_runs()
                            .any(|run| run.glyphs.iter().any(|g| g.glyph_id == 0))
                    {
                        // Missing primary glyph: discover the system fallback once, then
                        // reshape with the same family/attributes and normal fallback order.
                        load_fallback(fonts);
                        *fallback_loaded = true;
                        buffer.set_text(spec.text, &attrs, Shaping::Advanced, None);
                        buffer.shape_until_scroll(fonts, false);
                    }
                    let mut w: f32 = 0.0;
                    let mut lines = 0;
                    for run in buffer.layout_runs() {
                        w = w.max(run.line_w);
                        lines += 1;
                    }
                    let h = lines.max(1) as f32 * metrics.line_height;
                    let mut ink = (0, 0, w.ceil() as i32, h.ceil() as i32);
                    for run in buffer.layout_runs() {
                        for glyph in run.glyphs {
                            let phys = glyph.physical((0.0, run.line_y.ceil()), 1.0);
                            if let Some(img) = swash.get_image(fonts, phys.cache_key) {
                                let x = phys.x + img.placement.left;
                                let y = phys.y - img.placement.top;
                                ink.0 = ink.0.min(x);
                                ink.1 = ink.1.min(y);
                                ink.2 = ink.2.max(x + img.placement.width as i32);
                                ink.3 = ink.3.max(y + img.placement.height as i32);
                            }
                        }
                    }
                    Shaped {
                        w: w.ceil(),
                        h,
                        buffer,
                        ink,
                        pixmaps: Vec::new(),
                        used: frame,
                    }
                })
        };
        entry.used = frame;
        entry
    }

    /// Key width actually used for `max_w`: text that fits unconstrained
    /// shares the unconstrained entry.
    fn resolve_max(&mut self, spec: &TextSpec, max_w: Option<f32>) -> Option<f32> {
        let max_w = max_w.filter(|w| w.is_finite())?;
        if !spec.wrap && spec.ellipsize == Ellipsize::None {
            return None;
        }
        let natural = self.shape(spec, None).w;
        if natural <= max_w + 0.01 {
            None
        } else {
            Some(max_w)
        }
    }

    /// Size of the text laid out within `max_w` (wrap/ellipsize only).
    pub fn measure(&mut self, spec: &TextSpec, max_w: Option<f32>) -> (f32, f32) {
        if spec.text.is_empty() {
            return (0.0, self.line_height(spec));
        }
        let m = self.resolve_max(spec, max_w);
        let s = self.shape(spec, m);
        (s.w, s.h)
    }

    /// Largest ink overhang beyond the logical box, for damage/opacity layers.
    pub fn overhang(&mut self, spec: &TextSpec, max_w: Option<f32>) -> f32 {
        let m = self.resolve_max(spec, max_w);
        let s = self.shape(spec, m);
        (-(s.ink.0 as f32))
            .max(-(s.ink.1 as f32))
            .max(s.ink.2 as f32 - s.w)
            .max(s.ink.3 as f32 - s.h)
            .max(0.0)
    }

    /// Rendered text with its origin relative to the advance box.
    pub fn pixmap(
        &mut self,
        spec: &TextSpec,
        max_w: Option<f32>,
        color: Color,
        blur: f32,
    ) -> Option<&Raster> {
        if spec.text.is_empty() {
            return None;
        }
        let m = self.resolve_max(spec, max_w);
        let ck = (color, blur.max(0.0).round() as u32);
        self.shape(spec, m);
        let fonts = &mut self.fonts;
        let swash = &mut self.swash;
        let s = self.cache.get_mut(&self.lookup)?;
        if let Some(i) = s.pixmaps.iter().position(|(k, _)| *k == ck) {
            return Some(&s.pixmaps[i].1);
        }
        let extra = ck.1 as i32 * 2;
        let pad = PAD + extra;
        let (left, top, right, bottom) = s.ink;
        let (origin_x, origin_y) = (left - pad, top - pad);
        let pw = (right - left + 2 * pad).max(1) as u32;
        let ph = (bottom - top + 2 * pad).max(1) as u32;
        let mut pm = Pixmap::new(pw, ph)?;
        let data = pm.data_mut();
        for run in s.buffer.layout_runs() {
            for glyph in run.glyphs {
                let phys = glyph.physical((0.0, run.line_y.ceil()), 1.0);
                let Some(img) = swash.get_image(fonts, phys.cache_key) else {
                    continue;
                };
                let gx = phys.x + img.placement.left - origin_x;
                let gy = phys.y - img.placement.top - origin_y;
                let (gw, gh) = (img.placement.width as i32, img.placement.height as i32);
                for yy in 0..gh {
                    let py = gy + yy;
                    if py < 0 || py >= ph as i32 {
                        continue;
                    }
                    for xx in 0..gw {
                        let px = gx + xx;
                        if px < 0 || px >= pw as i32 {
                            continue;
                        }
                        let si = (yy * gw + xx) as usize;
                        let (r, g, b, a) = match img.content {
                            SwashContent::Mask => {
                                let a = img.data[si] as u32 * color.a as u32 / 255;
                                (color.r as u32, color.g as u32, color.b as u32, a)
                            }
                            SwashContent::SubpixelMask => {
                                let a = img.data[si * 4 + 1] as u32 * color.a as u32 / 255;
                                (color.r as u32, color.g as u32, color.b as u32, a)
                            }
                            SwashContent::Color => {
                                let d = &img.data[si * 4..si * 4 + 4];
                                (
                                    d[0] as u32,
                                    d[1] as u32,
                                    d[2] as u32,
                                    d[3] as u32 * color.a as u32 / 255,
                                )
                            }
                        };
                        if a == 0 {
                            continue;
                        }
                        let di = (py as usize * pw as usize + px as usize) * 4;
                        let inv = 255 - a;
                        let px_ = &mut data[di..di + 4];
                        px_[0] = ((r * a + px_[0] as u32 * inv) / 255) as u8;
                        px_[1] = ((g * a + px_[1] as u32 * inv) / 255) as u8;
                        px_[2] = ((b * a + px_[2] as u32 * inv) / 255) as u8;
                        px_[3] = (a + px_[3] as u32 * inv / 255).min(255) as u8;
                    }
                }
            }
        }
        if ck.1 > 0 {
            super::paint::blur(&mut pm, ck.1 as f32);
        }
        s.pixmaps.push((
            ck,
            Raster {
                pixmap: pm,
                x: origin_x,
                y: origin_y,
            },
        ));
        s.pixmaps.last().map(|(_, p)| p)
    }

    /// X offset of the char boundary `char_idx` (single line).
    pub fn cursor_x(&mut self, spec: &TextSpec, char_idx: usize) -> f32 {
        let byte = spec
            .text
            .char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(spec.text.len());
        if spec.text.is_empty() {
            return 0.0;
        }
        let s = self.shape(spec, None);
        let mut last = 0.0;
        for run in s.buffer.layout_runs() {
            for g in run.glyphs {
                if g.start >= byte {
                    return g.x;
                }
                last = g.x + g.w;
            }
        }
        last
    }

    /// Retain text and Swash across window closes; evict cold layouts per frame.
    pub fn end_frame(&mut self) -> bool {
        self.frame += 1;
        let before = self.cache.len();
        if before > 384 {
            let f = self.frame;
            self.cache.retain(|_, s| f - s.used < 4);
            if self.cache.len() != before {
                let keys: std::collections::HashSet<_> = self
                    .cache
                    .values()
                    .flat_map(|s| {
                        s.buffer.layout_runs().flat_map(|run| {
                            run.glyphs
                                .iter()
                                .map(move |g| g.physical((0.0, run.line_y.ceil()), 1.0).cache_key)
                        })
                    })
                    .collect();
                self.swash.image_cache.retain(|key, _| keys.contains(key));
                self.swash
                    .outline_command_cache
                    .retain(|key, _| keys.contains(key));
            }
        }
        self.cache.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(text: &str) -> TextSpec<'_> {
        TextSpec {
            text,
            font: Font::Sans,
            size: 28.0,
            weight: FontWeight::Normal,
            wrap: false,
            ellipsize: Ellipsize::None,
        }
    }

    #[test]
    fn metrics_come_from_selected_face() {
        let mut engine = TextEngine::new();
        for font in [Font::Sans, Font::Mono] {
            for weight in [FontWeight::Normal, FontWeight::Bold] {
                let spec = TextSpec {
                    font,
                    weight,
                    ..spec("Clock")
                };
                let id = engine
                    .fonts
                    .db()
                    .query(&cosmic_text::fontdb::Query {
                        families: &[Family::Name(family_name(font)), Family::SansSerif],
                        weight: if weight == FontWeight::Bold {
                            Weight::BOLD
                        } else {
                            Weight::NORMAL
                        },
                        ..Default::default()
                    })
                    .unwrap();
                let face = engine
                    .fonts
                    .get_font(
                        id,
                        if weight == FontWeight::Bold {
                            Weight::BOLD
                        } else {
                            Weight::NORMAL
                        },
                    )
                    .unwrap();
                let m = face.metrics();
                let scale = spec.size / m.units_per_em as f32;
                let expected = (m.ascent * scale).ceil()
                    + (-m.descent * scale).ceil()
                    + (m.leading.max(0.0) * scale).ceil();
                assert_eq!(engine.measure(&spec, None).1, expected);
                assert_eq!(
                    engine.measure(&TextSpec { text: "", ..spec }, None).1,
                    expected
                );
                assert_eq!(
                    engine
                        .measure(
                            &TextSpec {
                                text: "one\ntwo",
                                ..spec
                            },
                            None
                        )
                        .1,
                    expected * 2.0
                );
            }
        }
    }

    #[test]
    fn kali_ink_is_complete_without_changing_advance_or_cursor() {
        let mut engine = TextEngine::new();
        let spec = TextSpec {
            size: 18.2,
            weight: FontWeight::Bold,
            ..spec("\u{f327}")
        };
        let advance = engine.measure(&spec, None);
        let end = engine.cursor_x(&spec, 1);
        engine.shape(&spec, None);
        let shaped = engine
            .cache
            .get(&TextEngine::key(&spec, None, String::new()))
            .unwrap();
        let mut expected_alpha = 0u64;
        let mut right = 0;
        for run in shaped.buffer.layout_runs() {
            for glyph in run.glyphs {
                let phys = glyph.physical((0.0, run.line_y.ceil()), 1.0);
                let img = engine
                    .swash
                    .get_image(&mut engine.fonts, phys.cache_key)
                    .as_ref()
                    .unwrap();
                assert_eq!(img.content, SwashContent::Mask);
                expected_alpha += img.data.iter().map(|v| *v as u64).sum::<u64>();
                right = right.max(phys.x + img.placement.left + img.placement.width as i32);
            }
        }
        let raster = engine
            .pixmap(&spec, None, Color::hex(0xffffff), 0.0)
            .unwrap();
        assert!(raster.x + raster.pixmap.width() as i32 >= right + PAD);
        assert_eq!(
            raster
                .pixmap
                .pixels()
                .iter()
                .map(|p| p.alpha() as u64)
                .sum::<u64>(),
            expected_alpha
        );
        assert_eq!(engine.measure(&spec, None), advance);
        assert_eq!(engine.cursor_x(&spec, 1), end);
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;
    use std::{hint::black_box, time::Instant};
    #[test]
    fn bootstrap_only_contains_requested_families() {
        let fonts = primary_fonts();
        assert!(fonts
            .db()
            .faces()
            .all(|face| face.families.iter().any(|(name, _)| {
                name == family_name(Font::Sans)
                    || name == family_name(Font::Mono)
                    || name == family_name(Font::Icons)
            })));
    }
    #[test]
    fn demand_fallback_matches_system_fonts() {
        let mut full = TextEngine {
            fonts: FontSystem::new(),
            fallback_loaded: true,
            swash: SwashCache::new(),
            cache: HashMap::new(),
            lookup: TextKey::default(),
            frame: 0,
            metrics: HashMap::new(),
        };
        let mut lazy = TextEngine::new();
        for text in [
            "Ubuntu · áéíóú 󰖟",
            "漢字 العربية हिन्दी 🙂",
            "Mononoki 0123456789",
        ] {
            for font in [Font::Sans, Font::Mono] {
                let spec = TextSpec {
                    text,
                    font,
                    size: 18.0,
                    weight: FontWeight::Normal,
                    wrap: false,
                    ellipsize: Ellipsize::None,
                };
                let a = full
                    .pixmap(&spec, None, Color::rgb(255, 255, 255), 0.0)
                    .unwrap();
                let b = lazy
                    .pixmap(&spec, None, Color::rgb(255, 255, 255), 0.0)
                    .unwrap();
                assert_eq!(
                    (a.x, a.y, a.pixmap.width(), a.pixmap.height()),
                    (b.x, b.y, b.pixmap.width(), b.pixmap.height()),
                    "{text}"
                );
                assert_eq!(a.pixmap.data(), b.pixmap.data(), "{text}");
            }
        }
        assert!(lazy.fallback_loaded);
    }
    #[test]
    #[ignore = "microbenchmark: run in release with --ignored --nocapture"]
    fn bench_font_startup() {
        black_box(FontSystem::new());
        black_box(primary_fonts());
        let t = Instant::now();
        for _ in 0..10 {
            black_box(FontSystem::new());
        }
        let old = t.elapsed();
        let t = Instant::now();
        for _ in 0..10 {
            black_box(primary_fonts());
        }
        let new = t.elapsed();
        println!(
            "font startup: system={old:?}, selected={new:?}, speedup={:.2}x",
            old.as_secs_f64() / new.as_secs_f64()
        );
    }
}
