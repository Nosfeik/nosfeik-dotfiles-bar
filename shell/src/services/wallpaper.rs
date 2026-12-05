//! Wallpaper picker. Images live in ~/.config/wallpapers; the selected one
//! is ~/.config/wallpaper (a symlink, read by feh from the i3 autostart).
//! Thumbnails are decoded and scaled here, once, and cached on disk so eww
//! never has to load full-size images.

use super::util;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;

const COLUMNS: usize = 3;
const THUMB: (u32, u32) = (384, 216);
/// Background of the launcher search box (Aylur's `assets/wallpaper.png`).
const LAUNCHER_WIDTH: u32 = 640;
const EXTENSIONS: &[&str] = &["jpg", "jpeg", "png"];

static BACKGROUND_SEQ: AtomicU64 = AtomicU64::new(0);
static LIST: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
// At most one decoder/writer, plus one coalesced rescan. In particular two
// opens cannot write/rename the same thumbnail .tmp file concurrently.
static REFRESH: Mutex<(bool, bool)> = Mutex::new((false, false));

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| util::home().join(".config"))
}

fn wallpapers_dir() -> PathBuf {
    config_dir().join("wallpapers")
}

fn current_link() -> PathBuf {
    config_dir().join("wallpaper")
}

fn thumbs_dir() -> PathBuf {
    util::cache_dir().join("wallpapers")
}

fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_lowercase().as_str()))
}

fn scan() -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = std::fs::read_dir(wallpapers_dir())
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_image(p))
                .collect()
        })
        .unwrap_or_default();
    list.sort();
    list
}

/// Cache key: path + size + mtime, so edited files get a new thumbnail.
fn thumb_path(p: &Path) -> PathBuf {
    let mut h = DefaultHasher::new();
    p.hash(&mut h);
    if let Ok(m) = std::fs::metadata(p) {
        m.len().hash(&mut h);
        m.modified().ok().hash(&mut h);
    }
    thumbs_dir().join(format!("{:016x}.png", h.finish()))
}

fn current() -> Option<PathBuf> {
    std::fs::canonicalize(current_link()).ok()
}

fn publish(list: &[PathBuf], with_missing: bool) {
    let cur = current();
    let items: Vec<Value> = list
        .iter()
        .enumerate()
        .map(|(index, p)| {
            let thumb = thumb_path(p);
            let ready = thumb.exists();
            json!({
                "index": index,
                "name": p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                "thumb": if ready || with_missing { thumb.to_string_lossy().into_owned() } else { String::new() },
                "active": std::fs::canonicalize(p).ok() == cur,
            })
        })
        .collect();
    let rows: Vec<Value> = items
        .chunks(COLUMNS)
        .map(|c| Value::Array(c.to_vec()))
        .collect();
    crate::bus::publish(
        "wallpapers",
        &json!({ "dir": wallpapers_dir().to_string_lossy(), "count": list.len(), "rows": rows }),
    );
}

/// Write `img` resized as PNG atomically (tmp file + rename).
fn save_png(img: &image::DynamicImage, dest: &Path) -> Result<(), String> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = dest.with_extension("tmp");
    img.save_with_format(&tmp, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

fn open(p: &Path) -> Result<image::DynamicImage, String> {
    image::ImageReader::open(p)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| format!("{}: {e}", p.display()))
}

/// Give freed decode buffers back to the OS (images are several MB).
fn trim() {
    unsafe { libc::malloc_trim(0) };
}

/// Rescan the folder, publish at once and fill in missing thumbnails.
pub fn refresh() {
    let mut state = REFRESH.lock().unwrap_or_else(|e| e.into_inner());
    if state.0 {
        state.1 = true;
        return;
    }
    state.0 = true;
    drop(state);
    thread::spawn(|| loop {
        refresh_once();
        let mut state = REFRESH.lock().unwrap_or_else(|e| e.into_inner());
        if state.1 {
            state.1 = false;
        } else {
            state.0 = false;
            break;
        }
    });
}

fn refresh_once() {
    let list = scan();
    *LIST.lock().unwrap_or_else(|e| e.into_inner()) = list.clone();
    publish(&list, false);
    let missing: Vec<&PathBuf> = list.iter().filter(|p| !thumb_path(p).exists()).collect();
    if missing.is_empty() {
        return;
    }
    for p in missing {
        match open(p) {
            Ok(img) => {
                let t = img.resize_to_fill(THUMB.0, THUMB.1, image::imageops::FilterType::Triangle);
                if let Err(e) = save_png(&t, &thumb_path(p)) {
                    eprintln!("aylur-shell: wallpaper: {e}");
                }
            }
            Err(e) => eprintln!("aylur-shell: wallpaper: {e}"),
        }
    }
    trim();
    publish(&list, false);
}

/// Point ~/.config/wallpaper at `path`. A regular file there is moved into
/// the wallpapers folder first so nothing the user had is lost.
fn link_current(path: &Path) -> Result<(), String> {
    let link = current_link();
    match std::fs::symlink_metadata(&link) {
        Ok(m) if m.is_dir() => {
            return Err(format!(
                "{} is a directory; move its images to {}",
                link.display(),
                wallpapers_dir().display()
            ))
        }
        Ok(m) if m.is_file() => {
            std::fs::create_dir_all(wallpapers_dir()).map_err(|e| e.to_string())?;
            // keep a real extension so the picker lists it
            let ext = image::ImageReader::open(&link)
                .ok()
                .and_then(|r| r.with_guessed_format().ok())
                .and_then(|r| r.format())
                .and_then(|f| f.extensions_str().first().copied())
                .unwrap_or("jpg");
            let mut keep = wallpapers_dir().join(format!("previous-wallpaper.{ext}"));
            let mut n = 1;
            while keep.exists() {
                keep = wallpapers_dir().join(format!("previous-wallpaper-{n}.{ext}"));
                n += 1;
            }
            std::fs::rename(&link, &keep).map_err(|e| e.to_string())?;
        }
        _ => {}
    }
    let tmp = link.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(path, &tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &link).map_err(|e| e.to_string())
}

/// Paint the current wallpaper again: feh draws the root window at the screen
/// size it had at the time, so after a resize the new area would stay black.
pub fn repaint() {
    let link = current_link();
    if link.exists() {
        let _ = util::spawn("feh", &["--no-fehbg", "--bg-fill", &link.to_string_lossy()]);
    }
}

fn apply(path: PathBuf) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("wallpaper: {} is not a file", path.display()));
    }
    let path = std::fs::canonicalize(&path).map_err(|e| e.to_string())?;
    link_current(&path)?;
    util::spawn("feh", &["--no-fehbg", "--bg-fill", &path.to_string_lossy()])?;
    thread::spawn(move || {
        let list = LIST.lock().unwrap_or_else(|e| e.into_inner()).clone();
        publish(&list, false);
        // Refresh the launcher background and ask the UI to invalidate its image cache.
        let dest = config_dir().join("eww/assets/wallpaper.png");
        match open(&path) {
            Ok(img) => {
                let small = img.resize(
                    LAUNCHER_WIDTH,
                    u32::MAX,
                    image::imageops::FilterType::Triangle,
                );
                drop(img);
                match save_png(&small, &dest) {
                    Ok(()) => {
                        crate::bus::publish(
                            "wallpaper_background",
                            &json!({"path": dest, "seq": BACKGROUND_SEQ.fetch_add(1, Ordering::Relaxed) + 1}),
                        );
                    }
                    Err(e) => eprintln!("aylur-shell: wallpaper: {e}"),
                }
            }
            Err(e) => eprintln!("aylur-shell: wallpaper: {e}"),
        }
        trim();
    });
    Ok(())
}

pub fn command(args: &[&str]) -> Result<(), String> {
    match args {
        ["list"] => {
            refresh();
            Ok(())
        }
        ["set", index] => {
            let i: usize = index
                .parse()
                .map_err(|_| "wallpaper: set expects an index (see `list`)")?;
            let path = LIST
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(i)
                .cloned();
            apply(path.ok_or("wallpaper: no such index")?)
        }
        ["file", path] => apply(PathBuf::from(path)),
        _ => Err("wallpaper: expected list | set INDEX | file PATH".into()),
    }
}
