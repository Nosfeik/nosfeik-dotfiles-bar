//! Application list for the eww launcher, read from .desktop files.

use super::util;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// Upper bound of rows rendered by the launcher; eww rebuilds the whole
/// list on every keystroke, so this keeps typing snappy on a weak VM.
const MAX_RESULTS: usize = 50;
const TERMINAL: &str = "kitty";
/// Icons are drawn at 2.4em (~34px); 64px keeps them sharp without GTK
/// decoding 256px+ images for every row.
const ICON_SIZE: u16 = 64;

#[derive(Clone)]
struct App {
    id: String,
    name: String,
    comment: String,
    icon: String,
    exec: String,
    terminal: bool,
    haystack: String,
    lowercase_name: String,
}

#[derive(Default)]
struct Apps {
    list: Vec<App>,
    directories: Option<HashMap<PathBuf, Option<SystemTime>>>,
    icons: HashMap<String, Option<String>>,
    theme: Option<String>,
    /// desktop ids of the rows currently shown (for Enter in the launcher)
    shown: Vec<String>,
}

static APPS: Mutex<Option<Apps>> = Mutex::new(None);

pub fn start() {
    crate::bus::publish("apps", &Value::Array(Vec::new()));
}

pub fn command(args: &[&str]) -> Result<(), String> {
    match args {
        ["query", text @ ..] => {
            query(&text.join(" "));
            Ok(())
        }
        ["launch", id] => launch(id),
        ["launch-first"] => {
            let first = APPS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .and_then(|a| a.shown.first().cloned());
            first.map_or(Ok(()), |id| launch(&id))
        }
        _ => Err("apps: expected query [TEXT] | launch ID | launch-first".into()),
    }
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| util::home().join(".local/share"))];
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let sys = if sys.is_empty() {
        "/usr/local/share:/usr/share".to_string()
    } else {
        sys
    };
    dirs.extend(sys.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    // Some sessions override XDG_DATA_DIRS without including local/Flatpak exports.
    for dir in [
        PathBuf::from("/usr/local/share"),
        util::home().join(".local/share/flatpak/exports/share"),
        PathBuf::from("/var/lib/flatpak/exports/share"),
    ] {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Stat directory entries only; never read desktop files on an unchanged open.
/// Missing roots are included so creating an applications directory invalidates
/// the cache too. Descendant mtimes catch installs below an unchanged root.
fn directory_mtimes(roots: &[PathBuf]) -> HashMap<PathBuf, Option<SystemTime>> {
    let mut stamps = HashMap::new();
    let mut visited = HashSet::new();
    let mut stack = roots.to_vec();
    while let Some(dir) = stack.pop() {
        stamps.insert(dir.clone(), fs::metadata(&dir).and_then(|m| m.modified()).ok());
        let Ok(real) = fs::canonicalize(&dir) else { continue };
        if !visited.insert(real) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir() || (t.is_symlink() && path.is_dir())) {
                stack.push(path);
            }
        }
    }
    stamps
}

impl Apps {
    fn needs_rescan(&mut self, roots: &[PathBuf]) -> bool {
        let stamps = directory_mtimes(roots);
        if self.directories.as_ref() == Some(&stamps) {
            return false;
        }
        self.directories = Some(stamps);
        true
    }
}

fn current_desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_else(|_| "i3".into())
        .split(':')
        .map(|s| s.to_lowercase())
        .collect()
}

fn locale_keys() -> Vec<String> {
    let lang = std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LC_MESSAGES"))
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_default();
    let lang = lang.split('.').next().unwrap_or("").to_string();
    let mut keys = Vec::new();
    if !lang.is_empty() && lang != "C" && lang != "POSIX" {
        keys.push(lang.clone());
        if let Some((short, _)) = lang.split_once('_') {
            keys.push(short.to_string());
        }
    }
    keys
}

fn parse_desktop(path: &Path, id: String, desktops: &[String], locales: &[String]) -> Option<App> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut kv: HashMap<&str, &str> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry {
            if let Some((k, v)) = line.split_once('=') {
                kv.entry(k.trim()).or_insert(v.trim());
            }
        }
    }
    let flag = |k: &str| kv.get(k).is_some_and(|v| *v == "true");
    if kv.get("Type") != Some(&"Application") || flag("NoDisplay") || flag("Hidden") {
        return None;
    }
    let listed = |k: &str| {
        kv.get(k).map(|v| {
            v.split(';')
                .any(|d| !d.is_empty() && desktops.contains(&d.to_lowercase()))
        })
    };
    if listed("OnlyShowIn") == Some(false) || listed("NotShowIn") == Some(true) {
        return None;
    }
    let localized = |key: &str| -> String {
        locales
            .iter()
            .find_map(|l| kv.get(format!("{key}[{l}]").as_str()))
            .or_else(|| kv.get(key))
            .map(|s| s.to_string())
            .unwrap_or_default()
    };
    let name = localized("Name");
    let exec = kv.get("Exec")?.to_string();
    if name.is_empty() || exec.is_empty() {
        return None;
    }
    let comment = localized("Comment");
    let haystack = format!("{} {} {} {}", name, id, exec, comment).to_lowercase();
    Some(App {
        lowercase_name: name.to_lowercase(),
        id,
        name,
        comment,
        icon: kv.get("Icon").map(|s| s.to_string()).unwrap_or_default(),
        exec,
        terminal: flag("Terminal"),
        haystack,
    })
}

fn scan(roots: &[PathBuf]) -> Vec<App> {
    let desktops = current_desktops();
    let locales = locale_keys();
    let mut seen = HashMap::new();
    let mut list = Vec::new();
    for root in roots {
        let mut visited = HashSet::new();
        let mut stack = vec![root.clone()];
        while let Some(d) = stack.pop() {
            let Ok(real) = fs::canonicalize(&d) else { continue };
            if !visited.insert(real) {
                continue;
            }
            let Ok(rd) = fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if p.extension().and_then(|x| x.to_str()) != Some("desktop") {
                    continue;
                }
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('/', "-");
                // earlier data dirs (user dir first) shadow later ones
                if seen.insert(rel.clone(), ()).is_some() {
                    continue;
                }
                if let Some(app) = parse_desktop(&p, rel, &desktops, &locales) {
                    list.push(app);
                }
            }
        }
    }
    list.sort_by(|a, b| a.lowercase_name.cmp(&b.lowercase_name));
    list
}

fn gtk_icon_theme() -> Option<String> {
    let ini = fs::read_to_string(util::home().join(".config/gtk-3.0/settings.ini")).ok()?;
    ini.lines()
        .find_map(|l| l.trim().strip_prefix("gtk-icon-theme-name"))
        .map(|v| {
            v.trim_start_matches([' ', '='])
                .trim()
                .trim_matches('"')
                .to_string()
        })
        .filter(|v| !v.is_empty())
}

fn resolve_icon(name: &str, theme: Option<&str>) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    if name.starts_with('/') {
        return Path::new(name).exists().then(|| name.to_string());
    }
    let mut themes: Vec<&str> = theme.into_iter().collect();
    themes.extend(["Flat-Remix-Blue-Dark", "Adwaita", "hicolor"]);
    for t in themes {
        if let Some(p) = freedesktop_icons::lookup(name)
            .with_size(ICON_SIZE)
            .with_theme(t)
            .with_cache()
            .find()
        {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    ["png", "svg", "xpm"]
        .iter()
        .map(|ext| format!("/usr/share/pixmaps/{name}.{ext}"))
        .find(|p| Path::new(p).exists())
}

/// Shared with the notification server (app icons for notifications).
pub fn icon_path(name: &str) -> Option<String> {
    let mut guard = APPS.lock().unwrap_or_else(|e| e.into_inner());
    let apps = guard.get_or_insert_with(Default::default);
    if apps.theme.is_none() {
        apps.theme = Some(gtk_icon_theme().unwrap_or_default());
    }
    let theme = apps.theme.clone().filter(|t| !t.is_empty());
    apps.icons
        .entry(name.to_string())
        .or_insert_with(|| resolve_icon(name, theme.as_deref()))
        .clone()
}

/// Filter the app list and publish it. On opening (empty query), rescan only
/// when an applications directory changed. Typing uses the cached list.
pub fn query(text: &str) {
    let needle = text.trim().to_lowercase();
    let mut guard = APPS.lock().unwrap_or_else(|e| e.into_inner());
    let apps = guard.get_or_insert_with(Default::default);
    if apps.directories.is_none() || needle.is_empty() {
        let roots: Vec<_> = data_dirs().iter().map(|d| d.join("applications")).collect();
        if apps.needs_rescan(&roots) {
            apps.list = scan(&roots);
            apps.icons.clear();
            apps.theme = Some(gtk_icon_theme().unwrap_or_default());
        }
    }
    let mut hits: Vec<(u8, &App)> = apps
        .list
        .iter()
        .filter_map(|a| {
            let name = &a.lowercase_name;
            let rank = if needle.is_empty() || name.starts_with(&needle) {
                0
            } else if name.contains(&needle) {
                1
            } else if a.haystack.contains(&needle) {
                2
            } else {
                return None;
            };
            Some((rank, a))
        })
        .collect();
    hits.sort_by_key(|(rank, _)| *rank);
    let picked: Vec<App> = hits
        .into_iter()
        .take(MAX_RESULTS)
        .map(|(_, a)| a.clone())
        .collect();
    apps.shown = picked.iter().map(|a| a.id.clone()).collect();
    let theme = apps.theme.clone().filter(|t| !t.is_empty());
    let out: Vec<Value> = picked
        .iter()
        .map(|a| {
            let icon = apps
                .icons
                .entry(a.icon.clone())
                .or_insert_with(|| resolve_icon(&a.icon, theme.as_deref()))
                .clone()
                .unwrap_or_default();
            json!({
                "name": a.name,
                "desktop": a.id,
                "description": if a.comment.is_empty() { Value::Null } else { Value::String(a.comment.clone()) },
                "icon": icon,
            })
        })
        .collect();
    drop(guard);
    crate::bus::publish("apps", &Value::Array(out));
}

/// Strip desktop-entry field codes (%f, %U, ...) from an Exec line.
fn clean_exec(exec: &str) -> String {
    let mut out = String::with_capacity(exec.len());
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.next() {
                Some('%') => out.push('%'),
                _ => continue,
            }
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn launch(id: &str) -> Result<(), String> {
    let app = {
        let mut guard = APPS.lock().unwrap_or_else(|e| e.into_inner());
        let apps = guard.get_or_insert_with(Default::default);
        if apps.directories.is_none() {
            let roots: Vec<_> = data_dirs().iter().map(|d| d.join("applications")).collect();
            apps.needs_rescan(&roots);
            apps.list = scan(&roots);
        }
        apps.list.iter().find(|a| a.id == id).cloned()
    }
    .ok_or_else(|| format!("apps: no such application {id}"))?;
    let cmd = clean_exec(&app.exec);
    if app.terminal {
        util::spawn(TERMINAL, &["-e", "sh", "-c", &cmd])
    } else {
        util::spawn("sh", &["-c", &cmd])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescan_only_when_application_directories_change() {
        let temp = std::env::temp_dir().join(format!(
            "aylur-apps-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let root = temp.join("applications");
        let roots = vec![root.clone()];
        let mut apps = Apps::default();
        assert!(apps.needs_rescan(&roots));
        assert!(!apps.needs_rescan(&roots)); // even an empty cache stays valid
        let nested = root.join("vendor");
        fs::create_dir_all(&nested).unwrap();
        assert!(apps.needs_rescan(&roots)); // previously missing root
        assert!(!apps.needs_rescan(&roots));

        let root_time = fs::metadata(&root).unwrap().modified().unwrap();
        let entry = nested.join("burpsuite.desktop");
        fs::write(&entry, "[Desktop Entry]\nType=Application\nName=Burp Suite\nExec=burpsuite\n").unwrap();
        // Explicit timestamps avoid depending on filesystem clock resolution.
        let set_time = |dir: &Path, seconds| {
            fs::File::open(dir)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(
                    SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds),
                ))
                .unwrap();
        };
        set_time(&nested, 1);
        assert_eq!(fs::metadata(&root).unwrap().modified().unwrap(), root_time);
        assert!(apps.needs_rescan(&roots)); // descendant changed, root did not
        assert_eq!(scan(&roots)[0].id, "vendor-burpsuite.desktop");
        assert!(!apps.needs_rescan(&roots));
        fs::remove_file(entry).unwrap();
        set_time(&nested, 2);
        assert!(apps.needs_rescan(&roots));
        assert!(scan(&roots).is_empty());
        fs::remove_dir_all(&temp).unwrap();
        assert!(apps.needs_rescan(&roots));
        assert!(!apps.needs_rescan(&roots));
    }
}

#[cfg(test)]
mod startup_bench {
    use super::*;
    use std::{hint::black_box, time::Instant};
    #[test]
    #[ignore = "microbenchmark: run in release with --ignored --nocapture"]
    fn bench_apps_startup() {
        let roots: Vec<_> = data_dirs().iter().map(|d| d.join("applications")).collect();
        let t = Instant::now();
        for _ in 0..10 { black_box(scan(&roots)); }
        let old=t.elapsed();
        let t=Instant::now();
        for _ in 0..10 { start(); }
        let new=t.elapsed();
        println!("apps startup (scan deferred): scan={old:?}, empty topic={new:?}, speedup={:.2}x", old.as_secs_f64()/new.as_secs_f64());
    }
}
