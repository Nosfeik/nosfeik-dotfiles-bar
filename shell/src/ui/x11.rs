//! X11 backend and event loop (x11rb RustConnection).
//!
//! One thread: `poll()` on the X socket and on the bus wake pipe. Each open
//! window keeps its element tree, layout and a BGRA copy of what the server
//! shows (the MIT-SHM segment itself, or a Vec without SHM), so a frame only
//! uploads changed pixel regions, and nothing when the fingerprint of the
//! tree did not change.

use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xfixes::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::element::{Element, KeyPress, Kind, ScrollDir};
use super::hash::frame_hash_with_path;
use super::keys::{Keyboard, XK_DELETE, XK_END, XK_HOME};
use super::layout::{
    content_rects, element_at, hit_test, knob_size, node_at, Ctx, LNode, Layouter, RectF,
};
use super::paint::{ink_bounds, Painter};
use super::state::{Path, ViewState};
use super::text::TextSpec;
use super::{App, Effect, Rect, Screen, WindowKind, WindowSpec};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_TOOLTIP,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_STICKY,
        _NET_WM_NAME,
        _NET_WM_PID,
        UTF8_STRING,
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
        _XKB_RULES_NAMES,
    }
}

type R<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

const BLINK: Duration = Duration::from_millis(530);
fn trace_x11() -> bool {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TRACE.get_or_init(|| std::env::var_os("AYLUR_X11_TRACE").is_some())
}

const SCROLL_STEP: f32 = 48.0;

struct ShmBuf {
    seg: shm::Seg,
    ptr: *mut u8,
    len: usize,
}

enum Buf {
    Shm(ShmBuf),
    Plain(Vec<u8>),
}

impl Buf {
    fn bytes(&mut self) -> &mut [u8] {
        match self {
            // SAFETY: ptr/len come from a live shmat mapping owned by this Buf.
            Buf::Shm(s) => unsafe { std::slice::from_raw_parts_mut(s.ptr, s.len) },
            Buf::Plain(v) => v,
        }
    }
}

struct Win<M> {
    spec: WindowSpec,
    id: Window,
    gc: Gcontext,
    geom: Rect,
    tree: Option<Element<M>>,
    node: Option<LNode>,
    vs: ViewState,
    need_view: bool,
    need_paint: bool,
    reuse_layout: bool,
    full_upload: bool,
    last_hash: Option<u64>,
    hash_path: Vec<u32>,
    canvas: Option<Pixmap>,
    buf: Option<Buf>,
    bounding_shape: Option<Vec<Rectangle>>,
    input_shape: Option<Vec<(i16, i16, u16, u16)>>,
    pending_input: Option<(super::element::Key, String)>,
    /// Button held: (button, target path).
    press: Option<(u8, Path)>,
    /// Slider being dragged.
    drag: Option<Path>,
    has_focus: bool,
    damage: super::damage::Damage,
    damage_mask: Option<tiny_skia::Mask>,
    origin: (f32, f32),
    catcher: Option<Window>,
    backdrop: Option<Window>,
    backdrop_pixel: Option<u32>,
    mapped: bool,
    surface: Option<(u32, u32, u32)>,
    previous_focus: Option<Window>,
}

/// Geometry can change without changing the visual, input policy or XID.
fn reusable(a: &WindowSpec, b: &WindowSpec) -> bool {
    a.name == b.name
        && match (&a.kind, &b.kind) {
            (WindowKind::Dock { .. }, WindowKind::Dock { .. })
            | (WindowKind::Dialog { .. }, WindowKind::Dialog { .. }) => true,
            (
                WindowKind::Overlay {
                    close_on_outside: a,
                    click_through: b,
                    ..
                },
                WindowKind::Overlay {
                    close_on_outside: c,
                    click_through: d,
                    ..
                },
            ) => a == c && b == d,
            _ => false,
        }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct IRect {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl IRect {
    fn union(a: Option<IRect>, b: Option<IRect>) -> Option<IRect> {
        match (a, b) {
            (Some(a), Some(b)) => Some(IRect {
                x0: a.x0.min(b.x0),
                y0: a.y0.min(b.y0),
                x1: a.x1.max(b.x1),
                y1: a.y1.max(b.y1),
            }),
            (a, None) => a,
            (None, b) => b,
        }
    }
}

/// Swizzle u32 pixels into a reusable row, then compare/copy the entire row.
/// Byte arrays keep this safe even for an unaligned Plain buffer, on either endian.
fn upload_rows(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    scan: IRect,
    full: bool,
    row: &mut Vec<[u8; 4]>,
) -> Option<IRect> {
    let end = scan.x1.min(width);
    if scan.x0 >= end {
        return None;
    }
    row.resize(end - scan.x0, [0; 4]);
    let mut damage = None;
    for y in scan.y0..scan.y1.min(src.len() / (width * 4)) {
        let start = (y * width + scan.x0) * 4;
        let stop = (y * width + end) * 4;
        for (out, rgba) in row.iter_mut().zip(src[start..stop].as_chunks::<4>().0) {
            let p = u32::from_le_bytes(*rgba);
            *out = ((p & 0xff00ff00) | ((p >> 16) & 0xff) | ((p & 0xff) << 16)).to_le_bytes();
        }
        let old = &mut dst[start..stop];
        if full || old != row.as_flattened() {
            // Keep the old tight X damage bounds, without per-pixel comparisons
            // on unchanged rows (the common case).
            let (a, b) = if full {
                (0, row.len())
            } else {
                let pixels = old.as_chunks::<4>().0;
                let a = pixels
                    .iter()
                    .zip(row.iter())
                    .position(|(a, b)| a != b)
                    .unwrap();
                let b = pixels
                    .iter()
                    .zip(row.iter())
                    .rposition(|(a, b)| a != b)
                    .unwrap()
                    + 1;
                (a, b)
            };
            old.copy_from_slice(row.as_flattened());
            damage = IRect::union(
                damage,
                Some(IRect {
                    x0: scan.x0 + a,
                    y0: y,
                    x1: scan.x0 + b,
                    y1: y + 1,
                }),
            );
        }
    }
    damage
}

/// Diff in small tiles so sparse glyphs do not upload the empty area between
/// rows/columns. Coalesce only when the extra copied area is cheap.
fn upload_regions(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    scan: IRect,
    full: bool,
    row: &mut Vec<[u8; 4]>,
    rects: &mut Vec<IRect>,
) {
    rects.clear();
    static BBOX: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let bbox = *BBOX.get_or_init(|| std::env::var_os("AYLUR_UPLOAD_BBOX").is_some());
    static TILE_WIDTH: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let tile_width = *TILE_WIDTH.get_or_init(|| {
        std::env::var("AYLUR_UPLOAD_TILE_WIDTH")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|n| (16..=1024).contains(n))
            .unwrap_or(128)
    });
    if full || bbox {
        if let Some(r) = upload_rows(src, dst, width, scan, full, row) {
            rects.push(r);
        }
        return;
    }
    for y in (scan.y0..scan.y1).step_by(32) {
        for x in (scan.x0..scan.x1).step_by(tile_width) {
            let tile = IRect {
                x0: x,
                y0: y,
                x1: (x + tile_width).min(scan.x1),
                y1: (y + 32).min(scan.y1),
            };
            if let Some(mut r) = upload_rows(src, dst, width, tile, false, row) {
                let mut i = 0;
                while i < rects.len() {
                    let a = rects[i];
                    let u = IRect::union(Some(a), Some(r)).unwrap();
                    let area = |r: IRect| (r.x1 - r.x0) * (r.y1 - r.y0);
                    if area(u) <= area(a) + area(r) + 128 {
                        r = u;
                        rects.swap_remove(i);
                        i = 0;
                    } else {
                        i += 1;
                    }
                }
                rects.push(r);
            }
        }
    }
}

/// Fully opaque horizontal runs, merged vertically when consecutive rows agree.
/// Keep the compositor's exact raster (including inset/text/child shadows), but
/// exclude translucent margins: X11 cannot blend them without a compositor.
/// Antialiased boundary pixels also need blending, so they stay outside SHAPE.
fn alpha_region(canvas: &Pixmap) -> Vec<Rectangle> {
    let width = canvas.width() as usize;
    let mut rects: Vec<Rectangle> = Vec::new();
    let mut previous = Vec::<usize>::new();
    for (y, row) in canvas.data().chunks_exact(width * 4).enumerate() {
        let mut current = Vec::new();
        let mut x = 0;
        while x < width {
            if row[x * 4 + 3] != 255 {
                x += 1;
                continue;
            }
            let start = x;
            while x < width && row[x * 4 + 3] == 255 {
                x += 1;
            }
            let length = (x - start) as u16;
            let index = previous
                .iter()
                .copied()
                .find(|&i| rects[i].x == start as i16 && rects[i].width == length);
            let i = if let Some(i) = index {
                rects[i].height += 1;
                i
            } else {
                rects.push(Rectangle {
                    x: start as i16,
                    y: y as i16,
                    width: length,
                    height: 1,
                });
                rects.len() - 1
            };
            current.push(i);
        }
        previous = current;
    }
    rects
}

struct X {
    upload_row: Vec<[u8; 4]>,
    upload_rects: Vec<IRect>,
    put_chunk: Vec<u8>,
    conn: RustConnection,
    root: Window,
    visual: Visualid,
    colormap: Colormap,
    atoms: Atoms,
    shm: bool,
    shape: bool,
    compositor_selection: Atom,
    composited: bool,
    monitor: Rect,
    max_req: usize,
}

fn monitor_geometry(conn: &RustConnection, root: Window, fallback: (u16, u16)) -> Rect {
    let fb = Rect {
        x: 0,
        y: 0,
        w: fallback.0 as u32,
        h: fallback.1 as u32,
    };
    if conn
        .extension_information(randr::X11_EXTENSION_NAME)
        .ok()
        .flatten()
        .is_none()
    {
        return fb;
    }
    let Ok(Ok(rep)) = conn.randr_get_monitors(root, true).map(|c| c.reply()) else {
        return fb;
    };
    let m = rep
        .monitors
        .iter()
        .find(|m| m.primary)
        .or_else(|| rep.monitors.first());
    match m {
        Some(m) if m.width > 0 && m.height > 0 => Rect {
            x: m.x as i32,
            y: m.y as i32,
            w: m.width as u32,
            h: m.height as u32,
        },
        _ => fb,
    }
}

impl X {
    fn connect() -> R<X> {
        let (conn, screen_num) = x11rb::connect(None).map_err(e)?;
        let screen = conn.setup().roots[screen_num].clone();
        let root = screen.root;
        let visual = screen
            .allowed_depths
            .iter()
            .filter(|d| d.depth == 32)
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.class == VisualClass::TRUE_COLOR)
            .map(|v| v.visual_id)
            .ok_or("no 32-bit TrueColor visual")?;
        let colormap = conn.generate_id().map_err(e)?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual)
            .map_err(e)?;
        let atoms = Atoms::new(&conn).map_err(e)?.reply().map_err(e)?;
        let shm = conn
            .extension_information(shm::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some()
            && conn
                .shm_query_version()
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some()
            && std::env::var_os("AYLUR_NO_SHM").is_none();
        let shape = conn
            .extension_information(shape::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some();
        // Subscribe before querying the owner: a concurrent start/stop cannot be lost.
        conn.xfixes_query_version(5, 0)
            .map_err(e)?
            .reply()
            .map_err(e)?;
        let compositor_selection = conn
            .intern_atom(false, format!("_NET_WM_CM_S{screen_num}").as_bytes())
            .map_err(e)?
            .reply()
            .map_err(e)?
            .atom;
        conn.xfixes_select_selection_input(
            root,
            compositor_selection,
            xfixes::SelectionEventMask::SET_SELECTION_OWNER
                | xfixes::SelectionEventMask::SELECTION_WINDOW_DESTROY
                | xfixes::SelectionEventMask::SELECTION_CLIENT_CLOSE,
        )
        .map_err(e)?;
        let composited = conn
            .get_selection_owner(compositor_selection)
            .map_err(e)?
            .reply()
            .map_err(e)?
            .owner
            != x11rb::NONE;
        let monitor = monitor_geometry(
            &conn,
            root,
            (screen.width_in_pixels, screen.height_in_pixels),
        );
        if conn
            .extension_information(randr::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some()
        {
            conn.randr_select_input(root, randr::NotifyMask::SCREEN_CHANGE)
                .map_err(e)?;
        }
        conn.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new()
                .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY),
        )
        .map_err(e)?;
        let max_req = conn.maximum_request_bytes();
        Ok(X {
            upload_row: Vec::new(),
            upload_rects: Vec::new(),
            put_chunk: Vec::new(),
            conn,
            root,
            visual,
            colormap,
            atoms,
            shm,
            shape,
            compositor_selection,
            composited,
            monitor,
            max_req,
        })
    }

    /// Bound only fully opaque pixels of the unchanged compositor raster. INPUT shapes and the separate
    /// InputOnly outside-click catchers keep their existing policy.
    fn bound<M>(&self, w: &mut Win<M>) -> R<()> {
        if !self.shape {
            return Err("SHAPE extension required".into());
        }
        if self.composited {
            if w.bounding_shape.take().is_some() {
                self.conn
                    .shape_mask(shape::SO::SET, shape::SK::BOUNDING, w.id, 0, 0, x11rb::NONE)
                    .map_err(e)?;
            }
        } else if let Some(canvas) = &w.canvas {
            let rects = alpha_region(canvas);
            if !w.bounding_shape.as_ref().is_some_and(|old| {
                old.len() == rects.len()
                    && old.iter().zip(&rects).all(|(a, b)| {
                        (a.x, a.y, a.width, a.height) == (b.x, b.y, b.width, b.height)
                    })
            }) {
                let chunk = ((self.max_req - 32) / 8).max(1);
                if rects.is_empty() {
                    self.conn
                        .shape_rectangles(
                            shape::SO::SET,
                            shape::SK::BOUNDING,
                            ClipOrdering::UNSORTED,
                            w.id,
                            0,
                            0,
                            &[],
                        )
                        .map_err(e)?;
                }
                for (i, part) in rects.chunks(chunk).enumerate() {
                    self.conn
                        .shape_rectangles(
                            if i == 0 {
                                shape::SO::SET
                            } else {
                                shape::SO::UNION
                            },
                            shape::SK::BOUNDING,
                            ClipOrdering::UNSORTED,
                            w.id,
                            0,
                            0,
                            part,
                        )
                        .map_err(e)?;
                }
                w.bounding_shape = Some(rects);
            }
        }
        if let Some(id) = w.backdrop {
            self.conn
                .shape_mask(shape::SO::SET, shape::SK::BOUNDING, id, 0, 0, x11rb::NONE)
                .map_err(e)?;
            if !self.composited {
                self.conn
                    .shape_rectangles(
                        shape::SO::SET,
                        shape::SK::BOUNDING,
                        ClipOrdering::UNSORTED,
                        id,
                        0,
                        0,
                        &[],
                    )
                    .map_err(e)?;
            }
        }
        Ok(())
    }

    fn screen(&self) -> Screen {
        super::scale::global().screen(Screen {
            width: self.monitor.w,
            height: self.monitor.h,
        })
    }

    fn geometry(&self, kind: &WindowKind) -> Rect {
        super::scale::global().geometry(kind, self.monitor)
    }

    fn xkb_names(&self) -> Vec<String> {
        let Ok(Ok(rep)) = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms._XKB_RULES_NAMES,
                AtomEnum::STRING,
                0,
                1024,
            )
            .map(|c| c.reply())
        else {
            return Vec::new();
        };
        rep.value
            .split(|b| *b == 0)
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect()
    }

    fn create<M>(&self, spec: &WindowSpec) -> R<Win<M>> {
        let mut geom = self.geometry(&spec.kind);
        if matches!(
            spec.kind,
            WindowKind::Dialog { rect: None } | WindowKind::Overlay { rect: None, .. }
        ) {
            geom.w = 1;
            geom.h = 1;
        }
        self.create_at(spec, geom)
    }

    // Tooltips are positioned from the physical pointer and measured layout.
    fn create_at<M>(&self, spec: &WindowSpec, geom: Rect) -> R<Win<M>> {
        let c = &self.conn;
        let id = c.generate_id().map_err(e)?;
        let mut mask = EventMask::EXPOSURE
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::LEAVE_WINDOW
            | EventMask::ENTER_WINDOW;
        mask |= EventMask::KEY_PRESS | EventMask::FOCUS_CHANGE;
        let aux = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .colormap(self.colormap)
            .override_redirect(1)
            .event_mask(mask);
        c.create_window(
            32,
            id,
            self.root,
            geom.x as i16,
            geom.y as i16,
            geom.w as u16,
            geom.h as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            self.visual,
            &aux,
        )
        .map_err(e)?;
        let a = &self.atoms;
        c.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"aylur-shell\0aylur-shell\0",
        )
        .map_err(e)?;
        c.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            spec.name.as_bytes(),
        )
        .map_err(e)?;
        c.change_property8(
            PropMode::REPLACE,
            id,
            a._NET_WM_NAME,
            a.UTF8_STRING,
            spec.name.as_bytes(),
        )
        .map_err(e)?;
        c.change_property32(
            PropMode::REPLACE,
            id,
            a._NET_WM_PID,
            AtomEnum::CARDINAL,
            &[std::process::id()],
        )
        .map_err(e)?;
        match &spec.kind {
            WindowKind::Dock { .. } => {
                c.change_property32(
                    PropMode::REPLACE,
                    id,
                    a._NET_WM_WINDOW_TYPE,
                    AtomEnum::ATOM,
                    &[a._NET_WM_WINDOW_TYPE_DOCK],
                )
                .map_err(e)?;
                c.change_property32(
                    PropMode::REPLACE,
                    id,
                    a._NET_WM_STATE,
                    AtomEnum::ATOM,
                    &[a._NET_WM_STATE_ABOVE, a._NET_WM_STATE_STICKY],
                )
                .map_err(e)?;
            }
            WindowKind::Dialog { .. } => {
                c.change_property32(
                    PropMode::REPLACE,
                    id,
                    a._NET_WM_WINDOW_TYPE,
                    AtomEnum::ATOM,
                    &[a._NET_WM_WINDOW_TYPE_DIALOG],
                )
                .map_err(e)?;
                c.change_property32(
                    PropMode::REPLACE,
                    id,
                    a._NET_WM_STATE,
                    AtomEnum::ATOM,
                    &[a._NET_WM_STATE_ABOVE],
                )
                .map_err(e)?;
                c.change_property32(
                    PropMode::REPLACE,
                    id,
                    a.WM_PROTOCOLS,
                    AtomEnum::ATOM,
                    &[a.WM_DELETE_WINDOW],
                )
                .map_err(e)?;
                // WM_HINTS: InputHint, input = True
                c.change_property32(
                    PropMode::REPLACE,
                    id,
                    AtomEnum::WM_HINTS,
                    AtomEnum::WM_HINTS,
                    &[1, 1, 0, 0, 0, 0, 0, 0, 0],
                )
                .map_err(e)?;
                // WM_NORMAL_HINTS: US/P position+size, min = max = size (i3 floats it)
                let (x, y, w, h) = (geom.x as u32, geom.y as u32, geom.w, geom.h);
                let hints = [
                    1 | 2 | 4 | 8 | 16 | 32,
                    x,
                    y,
                    w,
                    h,
                    w,
                    h,
                    w,
                    h,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ];
                c.change_property32(
                    PropMode::REPLACE,
                    id,
                    AtomEnum::WM_NORMAL_HINTS,
                    AtomEnum::WM_SIZE_HINTS,
                    &hints,
                )
                .map_err(e)?;
            }
            WindowKind::Overlay { .. } => {}
        }
        let gc = c.generate_id().map_err(e)?;
        c.create_gc(gc, id, &CreateGCAux::new().graphics_exposures(0))
            .map_err(e)?;
        let catcher = if matches!(
            spec.kind,
            WindowKind::Dialog { .. }
                | WindowKind::Overlay {
                    close_on_outside: true,
                    ..
                }
        ) {
            let input = c.generate_id().map_err(e)?;
            let m = self.monitor;
            c.create_window(
                0,
                input,
                self.root,
                m.x as i16,
                m.y as i16,
                m.w as u16,
                m.h as u16,
                0,
                WindowClass::INPUT_ONLY,
                0,
                &CreateWindowAux::new()
                    .override_redirect(1)
                    .event_mask(EventMask::BUTTON_PRESS),
            )
            .map_err(e)?;
            Some(input)
        } else {
            None
        };
        Ok(Win {
            spec: spec.clone(),
            id,
            gc,
            geom,
            tree: None,
            node: None,
            vs: ViewState {
                blink_on: true,
                ..Default::default()
            },
            need_view: true,
            need_paint: true,
            reuse_layout: false,
            full_upload: true,
            last_hash: None,
            hash_path: Vec::new(),
            canvas: None,
            buf: None,
            bounding_shape: None,
            input_shape: None,
            pending_input: None,
            press: None,
            drag: None,
            has_focus: false,
            damage: Default::default(),
            damage_mask: None,
            origin: (0.0, 0.0),
            catcher,
            backdrop: None,
            backdrop_pixel: None,
            mapped: false,
            surface: None,
            previous_focus: None,
        })
    }

    fn map<M>(&self, w: &mut Win<M>) -> R<()> {
        if !w.mapped {
            if let Some(backdrop) = w.backdrop {
                self.conn.map_window(backdrop).map_err(e)?;
                self.conn
                    .configure_window(
                        backdrop,
                        &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                    )
                    .map_err(e)?;
            }
            if let Some(catcher) = w.catcher {
                self.conn.map_window(catcher).map_err(e)?;
                self.conn
                    .configure_window(
                        catcher,
                        &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                    )
                    .map_err(e)?;
            }
            self.conn.map_window(w.id).map_err(e)?;
            self.conn
                .configure_window(
                    w.id,
                    &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                )
                .map_err(e)?;
            if matches!(
                w.spec.kind,
                WindowKind::Dialog { .. }
                    | WindowKind::Overlay {
                        close_on_outside: true,
                        ..
                    }
            ) {
                if matches!(w.spec.kind, WindowKind::Dialog { .. }) {
                    w.previous_focus = Some(
                        self.conn
                            .get_input_focus()
                            .map_err(e)?
                            .reply()
                            .map_err(e)?
                            .focus,
                    );
                    self.conn
                        .set_input_focus(InputFocus::PARENT, w.id, x11rb::CURRENT_TIME)
                        .map_err(e)?;
                }
                self.conn
                    .grab_keyboard(
                        false,
                        w.id,
                        x11rb::CURRENT_TIME,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                    )
                    .map_err(e)?
                    .reply()
                    .map_err(e)?;
            }
            w.mapped = true;
        }
        Ok(())
    }

    fn free_buf(&self, buf: Buf) {
        if let Buf::Shm(s) = buf {
            let _ = self.conn.shm_detach(s.seg);
            // Wait for the server to detach before unmapping our side.
            let _ = self.conn.get_input_focus().map(|c| c.reply());
            // SAFETY: ptr came from shmat and is not used after this.
            unsafe { libc::shmdt(s.ptr as *const libc::c_void) };
        }
    }

    fn unmap<M>(&self, w: &mut Win<M>) {
        if !w.mapped {
            return;
        }
        if matches!(
            w.spec.kind,
            WindowKind::Dialog { .. }
                | WindowKind::Overlay {
                    close_on_outside: true,
                    ..
                }
        ) {
            let _ = self.conn.ungrab_keyboard(x11rb::CURRENT_TIME);
        }
        if let Some(focus) = w.previous_focus.take() {
            // The previous client may have closed while the popup was open.
            let valid = focus <= 1
                || self
                    .conn
                    .get_window_attributes(focus)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .is_some_and(|a| a.map_state == MapState::VIEWABLE);
            let _ = self.conn.set_input_focus(
                InputFocus::POINTER_ROOT,
                if valid { focus } else { self.root },
                x11rb::CURRENT_TIME,
            );
        }
        for id in [Some(w.id), w.catcher, w.backdrop].into_iter().flatten() {
            let _ = self.conn.unmap_window(id);
        }
        w.mapped = false;
    }

    fn destroy<M>(&self, mut w: Win<M>) {
        self.unmap(&mut w);
        if let Some(b) = w.buf.take() {
            self.free_buf(b);
        }
        if let Some((id, _, _)) = w.surface {
            let _ = self.conn.free_pixmap(id);
        }
        if let Some(catcher) = w.catcher {
            let _ = self.conn.destroy_window(catcher);
        }
        if let Some(backdrop) = w.backdrop {
            let _ = self.conn.destroy_window(backdrop);
        }
        let _ = self.conn.free_gc(w.gc);
        let _ = self.conn.destroy_window(w.id);
    }

    fn reopen<M>(&self, w: &mut Win<M>, spec: WindowSpec) -> R<()> {
        w.spec = spec;
        let m = self.monitor;
        for id in [w.catcher, w.backdrop].into_iter().flatten() {
            self.conn
                .configure_window(
                    id,
                    &ConfigureWindowAux::new()
                        .x(m.x)
                        .y(m.y)
                        .width(m.w)
                        .height(m.h),
                )
                .map_err(e)?;
        }
        w.vs = ViewState {
            blink_on: true,
            ..Default::default()
        };
        w.need_view = true;
        w.need_paint = true;
        w.full_upload = true;
        w.last_hash = None;
        w.press = None;
        w.drag = None;
        w.pending_input = None;
        w.has_focus = false;
        Ok(())
    }

    fn alloc_buf(&mut self, len: usize) -> Buf {
        if self.shm {
            match self.alloc_shm(len) {
                Some(b) => return Buf::Shm(b),
                None => {
                    eprintln!("aylur-shell: MIT-SHM failed, using plain PutImage");
                    self.shm = false;
                }
            }
        }
        Buf::Plain(vec![0; len])
    }

    fn alloc_shm(&self, len: usize) -> Option<ShmBuf> {
        // SAFETY: plain SysV shm calls; the mapping is owned by the returned ShmBuf.
        unsafe {
            let id = libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600);
            if id < 0 {
                return None;
            }
            let ptr = libc::shmat(id, std::ptr::null(), 0);
            if ptr as isize == -1 {
                libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
                return None;
            }
            let seg = self.conn.generate_id().ok();
            let ok = seg.is_some_and(|seg| {
                self.conn
                    .shm_attach(seg, id as u32, false)
                    .ok()
                    .is_some_and(|c| c.check().is_ok())
            });
            // Marked for deletion now; it lives until both sides detach.
            libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
            if !ok {
                libc::shmdt(ptr);
                return None;
            }
            std::ptr::write_bytes(ptr as *mut u8, 0, len);
            Some(ShmBuf {
                seg: seg?,
                ptr: ptr as *mut u8,
                len,
            })
        }
    }

    /// Convert the canvas to BGRA into the window buffer and upload what
    /// changed inside `region` (the whole window after Expose/resize).
    fn upload<M>(&mut self, w: &mut Win<M>, region: Option<IRect>) -> R<()> {
        // An unmapped window has no drawable storage. Populate its background
        // pixmap before MapWindow so the server's very first frame is current.
        if w.surface
            .is_none_or(|(_, a, b)| (a, b) != (w.geom.w, w.geom.h))
        {
            let id = self.conn.generate_id().map_err(e)?;
            self.conn
                .create_pixmap(32, id, w.id, w.geom.w as u16, w.geom.h as u16)
                .map_err(e)?;
            self.conn
                .change_window_attributes(
                    w.id,
                    &ChangeWindowAttributesAux::new().background_pixmap(id),
                )
                .map_err(e)?;
            if let Some((old, _, _)) = w.surface.replace((id, w.geom.w, w.geom.h)) {
                self.conn.free_pixmap(old).map_err(e)?;
            }
            w.full_upload = true;
        }
        let (ww, wh) = (w.geom.w as usize, w.geom.h as usize);
        if w.buf.as_ref().is_none_or(|b| match b {
            Buf::Shm(s) => s.len != ww * wh * 4,
            Buf::Plain(v) => v.len() != ww * wh * 4,
        }) {
            if let Some(b) = w.buf.take() {
                self.free_buf(b);
            }
            w.buf = Some(self.alloc_buf(ww * wh * 4));
            w.full_upload = true;
        }
        let Some(canvas) = w.canvas.as_ref() else {
            return Ok(());
        };
        let buf = w.buf.as_mut().expect("buffer allocated");
        let dst = buf.bytes();
        let src = canvas.data();
        let scan = if w.full_upload {
            Some(IRect {
                x0: 0,
                y0: 0,
                x1: ww,
                y1: wh,
            })
        } else {
            region
        };
        let scan = scan.unwrap_or(IRect {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 0,
        });
        upload_regions(
            src,
            dst,
            ww,
            scan,
            w.full_upload,
            &mut self.upload_row,
            &mut self.upload_rects,
        );
        if trace_x11() {
            eprintln!(
                "x11 upload-batch {} full={} count={} pixels={} scan={scan:?}",
                w.spec.name,
                w.full_upload,
                self.upload_rects.len(),
                self.upload_rects
                    .iter()
                    .map(|r| (r.x1 - r.x0) * (r.y1 - r.y0))
                    .sum::<usize>()
            );
        }
        w.full_upload = false;
        for i in 0..self.upload_rects.len() {
            let IRect { x0, y0, x1, y1 } = self.upload_rects[i];
            self.put(w, x0, y0, x1 - x0, y1 - y0)?;
        }
        if !self.upload_rects.is_empty() {
            self.finish_put(w)?;
        }
        Ok(())
    }

    // All rectangles refer to the same immutable segment. One barrier after
    // the batch protects it from next frame's writes, including Expose replay.
    fn finish_put<M>(&self, w: &Win<M>) -> R<()> {
        if matches!(w.buf, Some(Buf::Shm(_))) {
            self.conn.get_input_focus().map_err(e)?.reply().map_err(e)?;
        }
        Ok(())
    }

    /// Expose replays the existing server-format pixels; it never invalidates
    /// the tree hash. The background pixmap already contains the first frame.
    fn expose<M>(&mut self, w: &mut Win<M>, ev: &ExposeEvent) -> R<()> {
        let ready = w
            .canvas
            .as_ref()
            .is_some_and(|c| c.width() == w.geom.w && c.height() == w.geom.h);
        if !ready {
            w.need_paint = true;
            return Ok(());
        }
        if w.buf.is_none() || w.full_upload {
            return self.upload(w, None);
        }
        let x = (ev.x as usize).min(w.geom.w as usize);
        let y = (ev.y as usize).min(w.geom.h as usize);
        let width = (ev.width as usize).min(w.geom.w as usize - x);
        let height = (ev.height as usize).min(w.geom.h as usize - y);
        if width != 0 && height != 0 {
            self.put(w, x, y, width, height)?;
            self.finish_put(w)?;
        }
        Ok(())
    }

    fn put<M>(&mut self, w: &mut Win<M>, x: usize, y: usize, sw: usize, sh: usize) -> R<()> {
        if trace_x11() {
            eprintln!(
                "x11 upload {} mode={} rect={x},{y},{sw},{sh} pixels={} window={}x{}",
                w.spec.name,
                if matches!(w.buf, Some(Buf::Shm(_))) {
                    "shm"
                } else {
                    "plain"
                },
                sw * sh,
                w.geom.w,
                w.geom.h
            );
        }
        let c = &self.conn;
        let ww = w.geom.w as usize;
        match w.buf.as_mut() {
            Some(Buf::Shm(s)) => {
                c.shm_put_image(
                    w.surface.expect("surface").0,
                    w.gc,
                    w.geom.w as u16,
                    w.geom.h as u16,
                    x as u16,
                    y as u16,
                    sw as u16,
                    sh as u16,
                    x as i16,
                    y as i16,
                    32,
                    ImageFormat::Z_PIXMAP.into(),
                    false,
                    s.seg,
                    0,
                )
                .map_err(e)?;
            }
            Some(Buf::Plain(v)) => {
                let rows_per = ((self.max_req.saturating_sub(64)) / (sw * 4)).max(1);
                let mut row = y;
                let chunk = &mut self.put_chunk;
                chunk.clear();
                chunk.reserve(rows_per.min(sh) * sw * 4);
                while row < y + sh {
                    let n = rows_per.min(y + sh - row);
                    chunk.clear();
                    for r in row..row + n {
                        let s = (r * ww + x) * 4;
                        chunk.extend_from_slice(&v[s..s + sw * 4]);
                    }
                    c.put_image(
                        ImageFormat::Z_PIXMAP,
                        w.surface.expect("surface").0,
                        w.gc,
                        sw as u16,
                        n as u16,
                        x as i16,
                        row as i16,
                        0,
                        32,
                        chunk,
                    )
                    .map_err(e)?;
                    row += n;
                }
            }
            None => {}
        }
        if w.mapped {
            c.copy_area(
                w.surface.expect("surface").0,
                w.id,
                w.gc,
                x as i16,
                y as i16,
                x as i16,
                y as i16,
                sw as u16,
                sh as u16,
            )
            .map_err(e)?;
        }
        Ok(())
    }
}

/// Run `cmd` through `sh -c`, detached (the intermediate shell exits at once).
fn spawn(cmd: &str) {
    let r = Command::new("sh")
        .args(["-c", "sh -c \"$0\" </dev/null >/dev/null 2>&1 &", cmd])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(err) = r {
        eprintln!("aylur-shell: spawn {cmd:?}: {err}");
    }
}

pub(super) fn first_autofocus<M>(el: &Element<M>) -> Option<super::element::Key> {
    if !el.visible {
        return None;
    }
    if let Kind::Input {
        key,
        autofocus: true,
        ..
    } = &el.kind
    {
        return Some(key.clone());
    }
    (0..super::layout::child_count(el))
        .filter_map(|i| super::layout::child_at(el, i))
        .find_map(first_autofocus)
}

fn find_input<'a, M>(el: &'a Element<M>, k: &super::element::Key) -> Option<&'a Element<M>> {
    if let Kind::Input { key, .. } = &el.kind {
        if key == k {
            return Some(el);
        }
    }
    (0..super::layout::child_count(el))
        .filter_map(|i| super::layout::child_at(el, i))
        .find_map(|c| find_input(c, k))
}

fn path_has_style<M>(root: &Element<M>, path: &[u32], from: usize, pressed: bool) -> bool {
    (from..=path.len()).any(|n| {
        element_at(root, &path[..n]).is_some_and(|el| {
            if pressed {
                el.pressed.is_some()
            } else {
                el.hover.is_some()
            }
        })
    })
}

struct Engine<A: App> {
    app: A,
    x: X,
    cx: Ctx,
    kb: Keyboard,
    wins: Vec<Win<A::Msg>>,
    cached: Vec<Win<A::Msg>>,
    msgs: Vec<A::Msg>,
    windows_changed: bool,
    quit: bool,
    next_blink: Option<Instant>,
    timers: Vec<(&'static str, Instant)>,
    hovered_window: Option<Window>,
    tooltip: super::tooltip::Hover,
    tooltip_win: Option<Win<()>>,
    tooltip_cached: Option<Win<()>>,
}

impl<A: App> Engine<A> {
    fn hide_tooltip(&mut self) {
        if let Some(mut w) = self.tooltip_win.take() {
            self.x.unmap(&mut w);
            if let Some(b) = w.buf.take() {
                self.x.free_buf(b);
            }
            w.canvas = None;
            self.tooltip_cached = Some(w);
        }
    }

    fn refresh_tooltip(&mut self) -> R<()> {
        if self.wins.iter().any(|w| w.press.is_some()) {
            self.tooltip.dismiss();
            return Ok(());
        }
        // Resolve the nearest tooltip ancestor after view rebuilds as well as
        // pointer events, so removed or changed content cannot leave stale tips.
        let target = self.wins.iter().find_map(|w| {
            if self.hovered_window != Some(w.id) {
                return None;
            }
            let (px, py) = self.tooltip.pointer;
            let path = hit_test(
                w.node.as_ref()?,
                (px - w.geom.x) as f32 + w.origin.0,
                (py - w.geom.y) as f32 + w.origin.1,
            )?;
            let tree = w.tree.as_ref()?;
            (0..=path.len()).rev().find_map(|n| {
                let el = element_at(tree, &path[..n])?;
                let text = el.tooltip.as_ref().filter(|t| !t.is_empty())?;
                Some(super::tooltip::Target {
                    window: w.id,
                    path: path[..n].to_vec(),
                    text: text.clone(),
                })
            })
        });
        if self.tooltip.update(target, Instant::now()) {
            self.hide_tooltip();
        }
        let Some(target) = self.tooltip.take_due(Instant::now()).cloned() else {
            return Ok(());
        };
        let mut tree = super::tooltip::element(&target.text);
        self.cx.scale.element(&mut tree);
        let vs = ViewState::default();
        let mon = self.x.monitor;
        let inherit = self.cx.inherit();
        let max_width = mon.w.min(self.cx.scale.px(480.0) as u32) as f32;
        let (width, height) =
            Layouter::new(&mut self.cx, &vs).measure(&tree, &inherit, max_width, mon.h as f32);
        let (width, height) = (width.ceil().max(1.0) as u32, height.ceil().max(1.0) as u32);
        let (px, py) = self.tooltip.pointer;
        let x = (px + self.cx.scale.px(12.0) as i32)
            .clamp(mon.x, mon.x + mon.w.saturating_sub(width) as i32);
        let below = py + self.cx.scale.px(20.0) as i32;
        let y = if below + height as i32 <= mon.y + mon.h as i32 {
            below
        } else {
            py - height as i32 - self.cx.scale.px(8.0) as i32
        };
        let y = y.clamp(mon.y, mon.y + mon.h.saturating_sub(height) as i32);
        let spec = WindowSpec {
            name: "aylur-tooltip".into(),
            kind: WindowKind::Overlay {
                rect: Some(Rect {
                    x: x - mon.x,
                    y: y - mon.y,
                    w: width,
                    h: height,
                }),
                close_on_outside: false,
                click_through: true,
            },
        };
        let geom = Rect {
            x,
            y,
            w: width,
            h: height,
        };
        let mut w = if let Some(mut w) = self.tooltip_cached.take() {
            self.x.reopen(&mut w, spec)?;
            self.x
                .conn
                .configure_window(
                    w.id,
                    &ConfigureWindowAux::new()
                        .x(x)
                        .y(y)
                        .width(width)
                        .height(height),
                )
                .map_err(e)?;
            w.geom = geom;
            w
        } else {
            self.x.create_at::<()>(&spec, geom)?
        };
        self.x
            .conn
            .change_property32(
                PropMode::REPLACE,
                w.id,
                self.x.atoms._NET_WM_WINDOW_TYPE,
                AtomEnum::ATOM,
                &[self.x.atoms._NET_WM_WINDOW_TYPE_TOOLTIP],
            )
            .map_err(e)?;
        if self.x.shape {
            self.x
                .conn
                .shape_rectangles(
                    shape::SO::SET,
                    shape::SK::INPUT,
                    ClipOrdering::UNSORTED,
                    w.id,
                    0,
                    0,
                    &[],
                )
                .map_err(e)?;
        }
        let node = Layouter::new(&mut self.cx, &vs).layout(&tree, width as f32, height as f32);
        let mut canvas = Pixmap::new(width, height).ok_or("tooltip canvas")?;
        Painter::new(&mut self.cx, &vs)
            .paint_root(&tree, &node, &mut canvas);
        w.canvas = Some(canvas);
        self.x.bound(&mut w)?;
        self.x.upload(&mut w, None)?;
        self.x.map(&mut w)?;
        self.tooltip_win = Some(w);
        Ok(())
    }

    fn effects(&mut self, fx: Vec<Effect>) {
        for f in fx {
            match f {
                Effect::Spawn(cmd) => spawn(&cmd),
                Effect::WindowsChanged => self.windows_changed = true,
                Effect::Repaint => {
                    self.hide_tooltip();
                    for w in &mut self.wins {
                        w.need_view = true;
                        w.need_paint = true;
                        w.full_upload = true;
                    }
                }
                Effect::Timer { id, ms } => {
                    self.timers.retain(|(t, _)| *t != id);
                    self.timers
                        .push((id, Instant::now() + std::time::Duration::from_millis(ms)));
                }
                Effect::CancelTimer(id) => self.timers.retain(|(t, _)| *t != id),
                Effect::Quit => self.quit = true,
            }
        }
    }

    fn sync_windows(&mut self) -> R<()> {
        self.windows_changed = false;
        let specs = self.app.windows();
        let mut i = 0;
        let mut closed = false;
        while i < self.wins.len() {
            if specs.iter().any(|s| *s == self.wins[i].spec) {
                i += 1;
            } else {
                let mut w = self.wins.remove(i);
                self.x.unmap(&mut w);
                if self.hovered_window == Some(w.id) {
                    self.hovered_window = None;
                }
                self.hide_tooltip();
                self.tooltip.dismiss();
                // Retain only server surfaces, not view trees, raster buffers or SHM.
                if let Some(b) = w.buf.take() {
                    self.x.free_buf(b);
                }
                w.canvas = None;
                w.damage_mask = None;
                w.tree = None;
                w.node = None;
                w.damage = Default::default();
                self.cached.push(w);
                while self.cached.len() > 12
                    || self
                        .cached
                        .iter()
                        .map(|w| u64::from(w.geom.w) * u64::from(w.geom.h) * 4)
                        .sum::<u64>()
                        > 32 * 1024 * 1024
                {
                    self.x.destroy(self.cached.remove(0));
                }
                closed = true;
            }
        }
        if closed {
            self.cx.trim();
        }
        for s in specs {
            if !self.wins.iter().any(|w| w.spec == s) {
                let w = if let Some(i) = self.cached.iter().position(|w| reusable(&w.spec, &s)) {
                    let mut w = self.cached.remove(i);
                    self.x.reopen(&mut w, s)?;
                    w
                } else {
                    self.x.create(&s)?
                };
                self.wins.push(w);
            }
        }
        Ok(())
    }

    fn win_index(&self, id: Window) -> Option<usize> {
        self.wins.iter().position(|w| w.id == id)
    }

    fn mark_all_views(&mut self) {
        for w in &mut self.wins {
            w.need_view = true;
        }
    }

    fn outside(&mut self, i: usize) {
        let name = self.wins[i].spec.name.clone();
        let fx = self.app.on_outside_click(&name);
        self.effects(fx);
        self.mark_all_views();
    }

    fn set_hover(&mut self, i: usize, new: Option<Path>) {
        let w = &mut self.wins[i];
        if w.vs.hover == new {
            return;
        }
        let old = w.vs.hover.take();
        w.vs.hover = new.clone();
        let Some(tree) = w.tree.as_ref() else { return };
        let common = match (&old, &new) {
            (Some(a), Some(b)) => Some(a.iter().zip(b).take_while(|(x, y)| x == y).count()),
            _ => None,
        };
        let mut visual = false;
        let mut events = Vec::new();
        for (p, entered) in [(&old, false), (&new, true)] {
            let Some(p) = p else { continue };
            // prefixes not shared with the other path (lengths common+1 ..= len)
            let from = common.map_or(0, |c| c + 1);
            visual |= path_has_style(tree, p, from, false);
            for n in from..=p.len() {
                if let Some(f) = element_at(tree, &p[..n]).and_then(|el| el.on_hover.as_ref()) {
                    events.push(f(entered));
                }
            }
        }
        if visual {
            w.need_paint = true;
        }
        self.msgs.extend(events);
    }

    fn slider_value(
        scale: super::scale::Scale,
        n: &LNode,
        el: &Element<A::Msg>,
        px: f32,
        py: f32,
    ) -> Option<f32> {
        let Kind::Slider {
            dir,
            knob,
            thickness,
            ..
        } = &el.kind
        else {
            return None;
        };
        let c = n.content;
        let kd = if knob.is_some() {
            knob_size(*thickness, scale)
        } else {
            0.0
        };
        let v = match dir {
            super::element::Direction::Row => (px - (c.x + kd / 2.0)) / (c.w - kd).max(1.0),
            super::element::Direction::Column => {
                ((c.bottom() - kd / 2.0) - py) / (c.h - kd).max(1.0)
            }
        };
        Some(v.clamp(0.0, 1.0))
    }

    fn drag_slider(&mut self, i: usize, path: &Path, px: f32, py: f32) {
        let w = &self.wins[i];
        let (Some(tree), Some(node)) = (w.tree.as_ref(), w.node.as_ref()) else {
            return;
        };
        let (Some(el), Some(n)) = (element_at(tree, path), node_at(node, path)) else {
            return;
        };
        let Some(v) = Self::slider_value(self.cx.scale, n, el, px, py) else {
            return;
        };
        if let Kind::Slider {
            on_change: Some(f),
            value,
            ..
        } = &el.kind
        {
            if (v - value).abs() > 0.001 {
                self.msgs.push(f(v));
            }
        }
    }

    fn input_cursor_at(&mut self, i: usize, path: &Path, px: f32) {
        let w = &mut self.wins[i];
        let (Some(tree), Some(node)) = (w.tree.as_ref(), w.node.as_ref()) else {
            return;
        };
        let (Some(el), Some(n)) = (element_at(tree, path), node_at(node, path)) else {
            return;
        };
        let Kind::Input { key, value, .. } = &el.kind else {
            return;
        };
        let mut inh = self.cx.inherit();
        for k in 0..=path.len() {
            if let Some(a) = element_at(tree, &path[..k]) {
                inh = inh.child(&a.style);
            }
        }
        let spec = TextSpec {
            text: value,
            font: inh.font,
            size: inh.size,
            weight: inh.weight,
            wrap: false,
            ellipsize: super::element::Ellipsize::None,
        };
        let rel = px - n.content.x;
        let count = value.chars().count();
        let mut best = (f32::MAX, count);
        for ci in 0..=count {
            let d = (self.cx.text.cursor_x(&spec, ci) - rel).abs();
            if d < best.0 {
                best = (d, ci);
            }
        }
        w.vs.focus = Some(key.clone());
        w.vs.cursor.insert(key.clone(), best.1);
        w.vs.blink_on = true;
        w.need_paint = true;
    }

    fn button_press(&mut self, i: usize, button: u8, px: f32, py: f32) {
        let w = &self.wins[i];
        let (Some(tree), Some(node)) = (w.tree.as_ref(), w.node.as_ref()) else {
            return;
        };
        if let WindowKind::Overlay {
            close_on_outside: true,
            ..
        } = w.spec.kind
        {
            let mut rects = Vec::new();
            content_rects(tree, node, &mut rects);
            if !rects.iter().any(|r| r.contains(px, py)) {
                self.outside(i);
                return;
            }
        }
        if matches!(w.spec.kind, WindowKind::Dialog { .. }) && !w.has_focus {
            let _ = self
                .x
                .conn
                .set_input_focus(InputFocus::PARENT, w.id, x11rb::CURRENT_TIME);
        }
        let Some(path) = hit_test(node, px, py) else {
            return;
        };
        if button == 4 || button == 5 {
            let dir = if button == 4 {
                ScrollDir::Up
            } else {
                ScrollDir::Down
            };
            for n in (0..=path.len()).rev() {
                let p = &path[..n];
                let Some(el) = element_at(tree, p) else {
                    continue;
                };
                if let Some(f) = &el.on_scroll {
                    self.msgs.push(f(dir));
                    return;
                }
                if let Kind::Scroll { key, .. } = &el.kind {
                    let max = node_at(node, p).map_or(0.0, |n| n.scroll_max);
                    if max <= 0.0 {
                        continue;
                    }
                    let key = key.clone();
                    let w = &mut self.wins[i];
                    let cur = w.vs.scroll_offset(&key);
                    let step = if dir == ScrollDir::Up {
                        -SCROLL_STEP
                    } else {
                        SCROLL_STEP
                    };
                    w.vs.scroll
                        .insert(key, (cur + self.cx.scale.px(step)).clamp(0.0, max));
                    w.need_paint = true;
                    return;
                }
            }
            return;
        }
        // Innermost element that reacts to this button.
        for n in (0..=path.len()).rev() {
            let p: Path = path[..n].to_vec();
            let Some(el) = element_at(tree, &p) else {
                continue;
            };
            let handles = match button {
                1 => {
                    el.on_click.is_some()
                        || matches!(el.kind, Kind::Slider { .. } | Kind::Input { .. })
                }
                2 => el.on_middle_click.is_some(),
                3 => el.on_right_click.is_some(),
                _ => false,
            };
            if !handles {
                continue;
            }
            let is_slider = matches!(el.kind, Kind::Slider { .. });
            let is_input = matches!(el.kind, Kind::Input { .. });
            let styled = el.pressed.is_some();
            let w = &mut self.wins[i];
            w.press = Some((button, p.clone()));
            if button == 1 {
                w.vs.pressed = Some(p.clone());
                if styled {
                    w.need_paint = true;
                }
                if is_slider {
                    w.drag = Some(p.clone());
                    self.drag_slider(i, &p, px, py);
                }
                if is_input {
                    self.input_cursor_at(i, &p, px);
                }
            }
            return;
        }
    }

    fn button_release(&mut self, i: usize, button: u8, px: f32, py: f32) {
        let w = &mut self.wins[i];
        let Some((b, target)) = w.press.take() else {
            return;
        };
        if b != button {
            w.press = Some((b, target));
            return;
        }
        w.drag = None;
        if w.vs.pressed.take().is_some()
            && w.tree
                .as_ref()
                .is_some_and(|t| path_has_style(t, &target, target.len(), true))
        {
            w.need_paint = true;
        }
        let (Some(tree), Some(node)) = (w.tree.as_ref(), w.node.as_ref()) else {
            return;
        };
        let inside = node_at(node, &target).is_some_and(|n| n.rect.contains(px, py));
        if !inside {
            return;
        }
        let Some(el) = element_at(tree, &target) else {
            return;
        };
        let m = match button {
            1 => el.on_click.clone(),
            2 => el.on_middle_click.clone(),
            3 => el.on_right_click.clone(),
            _ => None,
        };
        self.msgs.extend(m);
    }

    fn key_press(&mut self, i: usize, keycode: u8, mask: u16) {
        if !self.kb.is_loaded() {
            let names = self.x.xkb_names();
            self.kb.load(&names);
        }
        let key = self.kb.translate(keycode, mask);
        if key.press == KeyPress::Escape {
            self.outside(i);
            return;
        }
        let w = &mut self.wins[i];
        let focused =
            w.vs.focus
                .clone()
                .and_then(|k| w.tree.as_ref().and_then(|t| find_input(t, &k)).map(|_| k));
        if let Some(k) = focused {
            let tree = w.tree.as_ref().expect("tree");
            let Some(Kind::Input {
                value,
                on_change,
                on_submit,
                ..
            }) = find_input(tree, &k).map(|e| &e.kind)
            else {
                return;
            };
            // Several key events may precede the next view/paint. Edit the
            // latest value, rather than the retained tree's previous frame.
            let value = w
                .pending_input
                .as_ref()
                .filter(|(key, _)| key == &k)
                .map_or(value.as_str(), |(_, value)| value.as_str());
            let chars: Vec<char> = value.chars().collect();
            let cur =
                w.vs.cursor
                    .get(&k)
                    .copied()
                    .unwrap_or(chars.len())
                    .min(chars.len());
            let mut new: Option<(String, usize)> = None;
            let mut moved: Option<usize> = None;
            let mut consumed = true;
            match (&key.press, key.sym) {
                (KeyPress::Char(s), _) => {
                    let mut v: String = chars[..cur].iter().collect();
                    v.push_str(s);
                    v.extend(&chars[cur..]);
                    new = Some((v, cur + s.chars().count()));
                }
                (KeyPress::Backspace, _) if cur > 0 => {
                    let v: String = chars[..cur - 1].iter().chain(&chars[cur..]).collect();
                    new = Some((v, cur - 1));
                }
                (KeyPress::Backspace, _) => {}
                (KeyPress::Left, _) => moved = Some(cur.saturating_sub(1)),
                (KeyPress::Right, _) => moved = Some((cur + 1).min(chars.len())),
                (KeyPress::Other, XK_HOME) => moved = Some(0),
                (KeyPress::Other, XK_END) => moved = Some(chars.len()),
                (KeyPress::Other, XK_DELETE) if cur < chars.len() => {
                    let v: String = chars[..cur].iter().chain(&chars[cur + 1..]).collect();
                    new = Some((v, cur));
                }
                (KeyPress::Enter, _) if on_submit.is_some() => {
                    self.msgs.extend(on_submit.clone());
                }
                _ => consumed = false,
            }
            if let Some((v, c)) = new {
                self.msgs.push(on_change(v.clone()));
                w.pending_input = Some((k.clone(), v));
                w.vs.cursor.insert(k.clone(), c);
            }
            if let Some(c) = moved {
                w.vs.cursor.insert(k, c);
            }
            if consumed {
                let now = Instant::now();
                self.next_blink = Some(now + BLINK);
                w.vs.blink_on = true;
                w.need_paint = true;
                return;
            }
        }
        if key.press != KeyPress::Other || key.sym != 0 {
            let name = self.wins[i].spec.name.clone();
            let fx = self.app.on_key(&name, key.press);
            self.effects(fx);
            self.mark_all_views();
        }
    }

    fn screen_changed(&mut self) {
        let screen = self
            .x
            .conn
            .setup()
            .roots
            .iter()
            .find(|s| s.root == self.x.root)
            .cloned();
        let fb = screen.map_or((1920, 1080), |s| (s.width_in_pixels, s.height_in_pixels));
        let mon = monitor_geometry(&self.x.conn, self.x.root, fb);
        if mon == self.x.monitor {
            return;
        }
        self.x.monitor = mon;
        for w in &mut self.wins {
            for id in [w.catcher, w.backdrop].into_iter().flatten() {
                let _ = self.x.conn.configure_window(
                    id,
                    &ConfigureWindowAux::new()
                        .x(mon.x)
                        .y(mon.y)
                        .width(mon.w)
                        .height(mon.h),
                );
            }
            w.full_upload = true;
            let g = self.x.geometry(&w.spec.kind);
            if g != w.geom {
                w.geom = g;
                let _ = self.x.conn.configure_window(
                    w.id,
                    &ConfigureWindowAux::new()
                        .x(g.x)
                        .y(g.y)
                        .width(g.w)
                        .height(g.h),
                );
            }
            w.need_view = true;
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::XfixesSelectionNotify(ev) if ev.selection == self.x.compositor_selection => {
                // Query the current owner, rather than replaying potentially stale queued events.
                if let Ok(Ok(owner)) = self
                    .x
                    .conn
                    .get_selection_owner(ev.selection)
                    .map(|c| c.reply())
                {
                    let composited = owner.owner != x11rb::NONE;
                    if composited != self.x.composited {
                        self.x.composited = composited;
                        self.hide_tooltip();
                        for w in &mut self.wins {
                            w.need_paint = true;
                            w.full_upload = true;
                        }
                    }
                }
            }
            Event::Expose(ev) => {
                if let Some(w) = self.tooltip_win.as_mut().filter(|w| w.id == ev.window) {
                    let _ = self.x.expose(w, &ev);
                }
                if let Some(i) = self.win_index(ev.window) {
                    let _ = self.x.expose(&mut self.wins[i], &ev);
                }
            }
            Event::EnterNotify(ev) => {
                self.hovered_window = Some(ev.event);
                if let Some(i) = self.win_index(ev.event) {
                    self.tooltip.pointer = (ev.root_x as i32, ev.root_y as i32);
                    let hit = self.wins[i].node.as_ref().and_then(|n| {
                        hit_test(
                            n,
                            ev.event_x as f32 + self.wins[i].origin.0,
                            ev.event_y as f32 + self.wins[i].origin.1,
                        )
                    });
                    self.set_hover(i, hit);
                }
            }
            Event::MotionNotify(ev) => {
                self.hovered_window = Some(ev.event);
                self.tooltip.pointer = (ev.root_x as i32, ev.root_y as i32);
                if let Some(i) = self.win_index(ev.event) {
                    let (px, py) = (
                        ev.event_x as f32 + self.wins[i].origin.0,
                        ev.event_y as f32 + self.wins[i].origin.1,
                    );
                    let hit = self.wins[i].node.as_ref().and_then(|n| hit_test(n, px, py));
                    self.set_hover(i, hit);
                    if let Some(p) = self.wins[i].drag.clone() {
                        self.drag_slider(i, &p, px, py);
                    }
                }
            }
            Event::LeaveNotify(ev) => {
                if self.hovered_window == Some(ev.event) {
                    self.hovered_window = None;
                    self.hide_tooltip();
                    self.tooltip.update(None, Instant::now());
                }
                if let Some(i) = self.win_index(ev.event) {
                    if ev.mode == NotifyMode::NORMAL && self.wins[i].drag.is_none() {
                        self.set_hover(i, None);
                    }
                }
            }
            Event::ButtonPress(ev) => {
                self.hide_tooltip();
                self.tooltip.dismiss();
                if let Some(i) = self.wins.iter().position(|w| w.catcher == Some(ev.event)) {
                    self.outside(i);
                } else if let Some(i) = self.win_index(ev.event) {
                    self.button_press(
                        i,
                        ev.detail,
                        ev.event_x as f32 + self.wins[i].origin.0,
                        ev.event_y as f32 + self.wins[i].origin.1,
                    );
                }
            }
            Event::ButtonRelease(ev) => {
                if let Some(i) = self.win_index(ev.event) {
                    self.button_release(
                        i,
                        ev.detail,
                        ev.event_x as f32 + self.wins[i].origin.0,
                        ev.event_y as f32 + self.wins[i].origin.1,
                    );
                }
            }
            Event::KeyPress(ev) => {
                if let Some(i) = self.win_index(ev.event) {
                    self.key_press(i, ev.detail, u16::from(ev.state));
                }
            }
            Event::FocusIn(ev) => {
                if let Some(i) = self.win_index(ev.event) {
                    if ev.mode == NotifyMode::NORMAL || ev.mode == NotifyMode::WHILE_GRABBED {
                        self.wins[i].has_focus = true;
                    }
                }
            }
            Event::FocusOut(ev) => {
                if let Some(i) = self.win_index(ev.event) {
                    let real = ev.mode == NotifyMode::NORMAL
                        && ev.detail != NotifyDetail::INFERIOR
                        && ev.detail != NotifyDetail::POINTER;
                    if real && self.wins[i].has_focus {
                        self.wins[i].has_focus = false;
                        self.outside(i);
                    }
                }
            }
            Event::ClientMessage(ev) => {
                if let Some(i) = self.win_index(ev.window) {
                    if ev.type_ == self.x.atoms.WM_PROTOCOLS
                        && ev.data.as_data32()[0] == self.x.atoms.WM_DELETE_WINDOW
                    {
                        self.outside(i);
                    }
                }
            }
            Event::ConfigureNotify(ev) => {
                if ev.window == self.x.root {
                    self.screen_changed();
                } else if let Some(i) = self.win_index(ev.window) {
                    let w = &mut self.wins[i];
                    if (ev.width as u32, ev.height as u32) != (w.geom.w, w.geom.h)
                        && ev.width > 0
                        && ev.height > 0
                    {
                        w.geom.w = ev.width as u32;
                        w.geom.h = ev.height as u32;
                        w.need_paint = true;
                        w.full_upload = true;
                    }
                }
            }
            Event::RandrScreenChangeNotify(_) => self.screen_changed(),
            Event::MappingNotify(_) => self.kb = Keyboard::new(),
            Event::PropertyNotify(ev) => {
                if ev.window == self.x.root && ev.atom == self.x.atoms._XKB_RULES_NAMES {
                    self.kb = Keyboard::new();
                }
            }
            Event::Error(err) => eprintln!("aylur-shell: X error: {err:?}"),
            _ => {}
        }
    }

    fn render(&mut self, i: usize) -> R<()> {
        static TIMINGS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let started = TIMINGS
            .get_or_init(|| std::env::var_os("AYLUR_RENDER_TIMINGS").is_some())
            .then(Instant::now);
        let screen = self.x.screen();
        let w = &mut self.wins[i];
        if w.need_view {
            w.reuse_layout = false;
            let mut tree = self.app.view(&w.spec.name, screen);
            self.cx.scale.element(&mut tree);
            // A uniform fullscreen dimmer needs no client canvas or SHM. Keep
            // it behind the InputOnly catcher and crop the dialog to its panel.
            if matches!(w.spec.kind, WindowKind::Dialog { rect: None }) {
                if let Some(color) = tree.style.background.take() {
                    let id = match w.backdrop {
                        Some(id) => id,
                        None => {
                            let id = self.x.conn.generate_id().map_err(e)?;
                            let m = self.x.monitor;
                            self.x
                                .conn
                                .create_window(
                                    32,
                                    id,
                                    self.x.root,
                                    m.x as i16,
                                    m.y as i16,
                                    m.w as u16,
                                    m.h as u16,
                                    0,
                                    WindowClass::INPUT_OUTPUT,
                                    self.x.visual,
                                    &CreateWindowAux::new()
                                        .override_redirect(1)
                                        .colormap(self.x.colormap)
                                        .border_pixel(0),
                                )
                                .map_err(e)?;
                            w.backdrop = Some(id);
                            id
                        }
                    };
                    let a = color.a as u32;
                    let pixel = (a << 24)
                        | ((color.r as u32 * a / 255) << 16)
                        | ((color.g as u32 * a / 255) << 8)
                        | (color.b as u32 * a / 255);
                    if w.backdrop_pixel != Some(pixel) {
                        self.x
                            .conn
                            .change_window_attributes(
                                id,
                                &ChangeWindowAttributesAux::new().background_pixel(pixel),
                            )
                            .map_err(e)?;
                        self.x.conn.clear_area(false, id, 0, 0, 0, 0).map_err(e)?;
                        w.backdrop_pixel = Some(pixel);
                    }
                } else if let Some(id) = w.backdrop.take() {
                    self.x.conn.destroy_window(id).map_err(e)?;
                    w.backdrop_pixel = None;
                }
            }
            w.tree = Some(tree);
            w.pending_input = None;
            w.need_view = false;
            w.need_paint = true;
            if matches!(w.spec.kind, WindowKind::Dialog { .. }) {
                let tree = w.tree.as_ref().expect("tree");
                let valid =
                    w.vs.focus
                        .as_ref()
                        .is_some_and(|k| find_input(tree, k).is_some());
                if !valid {
                    w.vs.focus = first_autofocus(tree);
                }
            }
        }
        if !w.need_paint {
            return Ok(());
        }
        w.need_paint = false;
        let Some(tree) = w.tree.as_ref() else {
            return Ok(());
        };
        let layout_geom = self.x.geometry(&w.spec.kind);
        let (ww, wh) = (layout_geom.w, layout_geom.h);
        let hash = frame_hash_with_path(tree, &w.vs, ww, wh, &mut w.hash_path);
        if w.last_hash == Some(hash) && !w.full_upload {
            return Ok(());
        }
        let layout_started = started.map(|_| Instant::now());
        let node = if std::mem::take(&mut w.reuse_layout) {
            w.node.take().unwrap_or_else(|| {
                Layouter::new(&mut self.cx, &w.vs).layout(tree, ww as f32, wh as f32)
            })
        } else {
            Layouter::new(&mut self.cx, &w.vs).layout(tree, ww as f32, wh as f32)
        };
        let full = RectF::new(0.0, 0.0, ww as f32, wh as f32);
        let crop = if matches!(
            w.spec.kind,
            WindowKind::Dialog { rect: None } | WindowKind::Overlay { rect: None, .. }
        ) {
            ink_bounds(tree, &node)
                .and_then(|r| r.intersect(&full))
                .map(|r| {
                    RectF::new(
                        r.x.floor(),
                        r.y.floor(),
                        r.right().ceil() - r.x.floor(),
                        r.bottom().ceil() - r.y.floor(),
                    )
                })
                .unwrap_or(RectF::new(0.0, 0.0, 1.0, 1.0))
        } else {
            full
        };
        let geom = Rect {
            x: layout_geom.x + crop.x as i32,
            y: layout_geom.y + crop.y as i32,
            w: crop.w as u32,
            h: crop.h as u32,
        };
        if geom != w.geom || w.origin != (crop.x, crop.y) {
            if trace_x11() {
                eprintln!("x11 configure {} {:?} -> {:?}", w.spec.name, w.geom, geom);
            }
            w.geom = geom;
            w.origin = (crop.x, crop.y);
            w.full_upload = true;
            self.x
                .conn
                .configure_window(
                    w.id,
                    &ConfigureWindowAux::new()
                        .x(geom.x)
                        .y(geom.y)
                        .width(geom.w)
                        .height(geom.h),
                )
                .map_err(e)?;
            if matches!(w.spec.kind, WindowKind::Dialog { .. }) {
                let (x, y, a, b) = (geom.x as u32, geom.y as u32, geom.w, geom.h);
                let hints = [
                    1 | 2 | 4 | 8 | 16 | 32,
                    x,
                    y,
                    a,
                    b,
                    a,
                    b,
                    a,
                    b,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ];
                self.x
                    .conn
                    .change_property32(
                        PropMode::REPLACE,
                        w.id,
                        AtomEnum::WM_NORMAL_HINTS,
                        AtomEnum::WM_SIZE_HINTS,
                        &hints,
                    )
                    .map_err(e)?;
            }
        }
        if let WindowKind::Overlay {
            click_through: true,
            ..
        } = w.spec.kind
        {
            if self.x.shape {
                let mut rects = Vec::new();
                content_rects(tree, &node, &mut rects);
                let rects: Vec<Rectangle> = rects
                    .iter()
                    .filter_map(|r| r.intersect(&crop))
                    .map(|r| Rectangle {
                        x: (r.x.floor() - crop.x) as i16,
                        y: (r.y.floor() - crop.y) as i16,
                        width: r.w.ceil() as u16,
                        height: r.h.ceil() as u16,
                    })
                    .collect();
                let sig: Vec<(i16, i16, u16, u16)> = rects
                    .iter()
                    .map(|r| (r.x, r.y, r.width, r.height))
                    .collect();
                if w.input_shape.as_ref() != Some(&sig) {
                    self.x
                        .conn
                        .shape_rectangles(
                            shape::SO::SET,
                            shape::SK::INPUT,
                            ClipOrdering::UNSORTED,
                            w.id,
                            0,
                            0,
                            &rects,
                        )
                        .map_err(e)?;
                    w.input_shape = Some(sig);
                }
            }
        }
        let resized = w
            .canvas
            .as_ref()
            .is_none_or(|c| c.width() != geom.w || c.height() != geom.h);
        if resized {
            w.canvas = Some(Pixmap::new(geom.w, geom.h).ok_or("canvas")?);
            w.full_upload = true;
        }
        w.damage.update(tree, &node, &w.vs, crop, w.full_upload);
        if trace_x11() {
            eprintln!(
                "x11 frame {} full={} blink={} count={} damage={:?} pixels={}",
                w.spec.name,
                w.full_upload,
                w.vs.blink_on,
                w.damage.rects.len(),
                w.damage.rects,
                w.damage.rects.iter().map(|r| r.w * r.h).sum::<f32>()
            );
        }
        if w.damage_mask
            .as_ref()
            .is_none_or(|m| m.width() != geom.w || m.height() != geom.h)
        {
            w.damage_mask = Some(tiny_skia::Mask::new(geom.w, geom.h).ok_or("damage mask")?);
        }
        let paint_started = started.map(|_| Instant::now());
        let mask = w.damage_mask.as_mut().expect("mask");
        let canvas = w.canvas.as_mut().expect("canvas");
        // Masking large vector backgrounds costs more than an unmasked paint.
        // This only chooses the client raster path: upload still diffs the tight
        // damage bounds and sends changed pixels, never the shadow margins.
        let unmasked =
            w.damage.rects.iter().map(|r| r.w * r.h).sum::<f32>() > crop.w * crop.h * 0.4;
        if unmasked {
            canvas.data_mut().fill(0);
            Painter::new(&mut self.cx, &w.vs)
                .paint_region(tree, &node, canvas, w.origin.0, w.origin.1);
        }
        for r in w.damage.rects.iter().filter(|_| !unmasked) {
            let (x, y) = ((r.x - crop.x) as usize, (r.y - crop.y) as usize);
            let (rw, rh) = (r.w as usize, r.h as usize);
            let stride = geom.w as usize;
            for row in y..y + rh {
                canvas.data_mut()[(row * stride + x) * 4..(row * stride + x + rw) * 4].fill(0);
                mask.data_mut()[row * stride + x..row * stride + x + rw].fill(255);
            }
            Painter::new(&mut self.cx, &w.vs)
                .paint_damage(tree, &node, canvas, w.origin, mask, *r);
            for row in y..y + rh {
                mask.data_mut()[row * stride + x..row * stride + x + rw].fill(0);
            }
        }
        self.x.bound(w)?;
        w.node = Some(node);
        w.last_hash = Some(hash);
        self.cx.end_frame();
        let upload_started = started.map(|_| Instant::now());
        // Convert/diff the frame before issuing SHM requests. Upload only the
        // changed tiles, then synchronize once for the entire frame.
        let mut scan = None;
        for r in &w.damage.rects {
            scan = IRect::union(
                scan,
                Some(IRect {
                    x0: (r.x - crop.x) as usize,
                    y0: (r.y - crop.y) as usize,
                    x1: (r.right() - crop.x) as usize,
                    y1: (r.bottom() - crop.y) as usize,
                }),
            );
        }
        self.x.upload(w, scan)?;
        self.x.map(w)?;
        if let (Some(a), Some(b), Some(c), Some(d)) =
            (started, layout_started, paint_started, upload_started)
        {
            let pixels: f32 = w.damage.rects.iter().map(|r| r.w * r.h).sum();
            eprintln!("render {} view_hash_us={} layout_damage_us={} paint_us={} upload_us={} rects={} pixels={}/{}",
                w.spec.name,(b-a).as_micros(),(c-b).as_micros(),(d-c).as_micros(),d.elapsed().as_micros(),
                w.damage.rects.len(),pixels as u64,w.geom.w as u64*w.geom.h as u64);
        }
        Ok(())
    }

    fn process_msgs(&mut self) {
        while !self.msgs.is_empty() {
            let msgs = std::mem::take(&mut self.msgs);
            for m in msgs {
                let fx = self.app.update(m);
                self.effects(fx);
            }
            self.mark_all_views();
        }
    }

    fn process_bus(&mut self) {
        for item in crate::bus::drain() {
            match item {
                crate::bus::Inbound::Topic(t, v) => {
                    for name in self.app.on_topic(t, &v) {
                        for w in self.wins.iter_mut().filter(|w| w.spec.name == name) {
                            w.need_view = true;
                        }
                    }
                }
                crate::bus::Inbound::Command(args, reply) => {
                    let (res, fx) = self.app.on_command(&args);
                    let _ = reply.send(res);
                    self.effects(fx);
                    self.mark_all_views();
                }
            }
        }
        let fx = self.app.take_effects();
        self.effects(fx);
    }

    fn fire_timers(&mut self) {
        let now = Instant::now();
        let due: Vec<&'static str> = self
            .timers
            .iter()
            .filter(|(_, t)| *t <= now)
            .map(|(id, _)| *id)
            .collect();
        if due.is_empty() {
            return;
        }
        self.timers.retain(|(_, t)| *t > now);
        for id in due {
            let fx = self.app.on_timer(id);
            self.effects(fx);
        }
        self.mark_all_views();
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.timers
            .iter()
            .map(|(_, t)| *t)
            .chain(self.next_blink)
            .chain(self.tooltip.deadline)
            .min()
    }

    fn blink(&mut self) {
        let now = Instant::now();
        let any_focus = self
            .wins
            .iter()
            .any(|w| w.vs.focus.is_some() && w.has_focus);
        if !any_focus {
            self.next_blink = None;
            return;
        }
        match self.next_blink {
            Some(t) if now >= t => {
                for w in self
                    .wins
                    .iter_mut()
                    .filter(|w| w.vs.focus.is_some() && w.has_focus)
                {
                    w.reuse_layout = !w.need_paint && !w.need_view;
                    w.vs.blink_on = !w.vs.blink_on;
                    w.need_paint = true;
                }
                self.next_blink = Some(now + BLINK);
            }
            Some(_) => {}
            None => self.next_blink = Some(now + BLINK),
        }
    }
}

fn wake_pipe() -> R<(i32, i32)> {
    let mut fds = [0i32; 2];
    // SAFETY: fds is a valid 2-element array.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok((fds[0], fds[1]))
}

fn drain_pipe(fd: i32) {
    let mut buf = [0u8; 64];
    // SAFETY: reading into a local buffer from our own non-blocking pipe.
    while unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) } > 0 {}
}

pub fn run<A: App>(app: A) -> R<()> {
    let x = X::connect()?;
    let (wake_r, wake_w) = wake_pipe()?;
    crate::bus::set_wake_fd(wake_w);
    let mut en = Engine {
        app,
        x,
        cx: Ctx {
            scale: super::scale::global(),
            ..Ctx::default()
        },
        kb: Keyboard::new(),
        wins: Vec::new(),
        cached: Vec::new(),
        msgs: Vec::new(),
        windows_changed: false,
        quit: false,
        next_blink: None,
        timers: Vec::new(),
        hovered_window: None,
        tooltip: super::tooltip::Hover::default(),
        tooltip_win: None,
        tooltip_cached: None,
    };
    en.sync_windows()?;
    let xfd = en.x.conn.stream().as_raw_fd();
    loop {
        while let Some(ev) = en.x.conn.poll_for_event().map_err(e)? {
            en.event(ev);
        }
        en.process_bus();
        en.fire_timers();
        en.process_msgs();
        if en.quit {
            break;
        }
        if en.windows_changed {
            en.sync_windows()?;
        }
        en.blink();
        for i in 0..en.wins.len() {
            if let Err(err) = en.render(i) {
                eprintln!("aylur-shell: render {}: {err}", en.wins[i].spec.name);
            }
        }
        en.refresh_tooltip()?;
        en.x.conn.flush().map_err(e)?;
        // Replies read while rendering may have queued events.
        if let Some(ev) = en.x.conn.poll_for_event().map_err(e)? {
            en.event(ev);
            continue;
        }
        let timeout = en.next_deadline().map_or(-1, |t| {
            t.saturating_duration_since(Instant::now()).as_millis() as i32 + 1
        });
        let mut fds = [
            libc::pollfd {
                fd: xfd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_r,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: fds is a valid array of pollfd.
        let r = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
        if r < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(err.to_string());
            }
        }
        if fds[1].revents != 0 {
            drain_pipe(wake_r);
        }
        if fds[0].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            return Err("X connection closed".into());
        }
    }
    en.hide_tooltip();
    if let Some(w) = en.tooltip_cached.take() {
        en.x.destroy(w);
    }
    for w in std::mem::take(&mut en.wins)
        .into_iter()
        .chain(std::mem::take(&mut en.cached))
    {
        en.x.destroy(w);
    }
    let _ = en.x.conn.flush();
    Ok(())
}

#[cfg(test)]
mod upload_tests {
    use super::*;
    use std::hint::black_box;

    fn old(src: &[u8], dst: &mut [u8], width: usize, scan: IRect, full: bool) -> Option<IRect> {
        let mut damage = None;
        for y in scan.y0..scan.y1 {
            for x in scan.x0..scan.x1 {
                let i = (y * width + x) * 4;
                let p = [src[i + 2], src[i + 1], src[i], src[i + 3]];
                if dst[i..i + 4] != p {
                    dst[i..i + 4].copy_from_slice(&p);
                    damage = IRect::union(
                        damage,
                        Some(IRect {
                            x0: x,
                            y0: y,
                            x1: x + 1,
                            y1: y + 1,
                        }),
                    );
                }
            }
        }
        if full {
            Some(scan)
        } else {
            damage
        }
    }

    fn random(len: usize) -> Vec<u8> {
        let mut rng = 0x12345678u32;
        (0..len)
            .map(|_| {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                rng as u8
            })
            .collect()
    }

    #[test]
    #[ignore = "requires an isolated X server; run with --ignored --test-threads=1"]
    fn compositor_switch_restores_pixels_and_preserves_input() {
        let mut en = Engine {
            app: crate::views::ShellApp::new(),
            x: X::connect().unwrap(),
            cx: Ctx::default(),
            kb: Keyboard::new(),
            wins: vec![],
            cached: vec![],
            msgs: vec![],
            windows_changed: false,
            quit: false,
            next_blink: None,
            timers: vec![],
            hovered_window: None,
            tooltip: super::super::tooltip::Hover::default(),
            tooltip_win: None,
            tooltip_cached: None,
        };
        let observer = X::connect().unwrap();
        let owner = observer.conn.generate_id().unwrap();
        observer
            .conn
            .create_window(
                0,
                owner,
                observer.root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_ONLY,
                0,
                &CreateWindowAux::new(),
            )
            .unwrap();
        let switch = |en: &mut Engine<crate::views::ShellApp>, composited: bool| {
            observer
                .conn
                .set_selection_owner(
                    if composited { owner } else { x11rb::NONE },
                    en.x.compositor_selection,
                    x11rb::CURRENT_TIME,
                )
                .unwrap();
            observer.conn.get_input_focus().unwrap().reply().unwrap();
            loop {
                let ev = en.x.conn.wait_for_event().unwrap();
                let selection = matches!(ev, Event::XfixesSelectionNotify(_));
                if selection {
                    en.event(ev);
                    break;
                }
                // This test compares an unchanged view. Pointer/focus events
                // caused by mapping another popup belong to the reuse test.
            }
            assert_eq!(en.x.composited, composited);
        };
        assert!(!en.x.composited, "start this test without a compositor");
        for name in [
            "bar",
            "calendar",
            "quicksettings",
            "app_launcher",
            "app_launcher_pa",
            "clipboard",
            "wallpapers",
            "powermenu",
            "display",
            "keyboard",
            "notifications_popup",
            "osd",
        ] {
            en.app.on_command(&["close-all".into()]).0.unwrap();
            if name == "bar" {
                en.app.on_command(&["bar".into(), "default".into(), "left".into()]).0.unwrap();
            } else if name == "notifications_popup" {
                en.app.on_topic(
                    "notifications",
                    &serde_json::json!({"popups": [{"id":1,"summary":"test"}]}),
                );
            } else if name == "osd" {
                en.app
                    .on_topic("osd", &serde_json::json!({"kind":"volume"}));
            } else {
                let view = if name == "app_launcher_pa" { "app_launcher" } else { name };
                en.app.on_command(&["open".into(), view.into()]).0.unwrap();
                if name == "app_launcher_pa" {
                    en.app.update(crate::views::Msg::Input("launcher", "pa".into()));
                }
            }
            en.sync_windows().unwrap();
            switch(&mut en, true);
            for i in 0..en.wins.len() {
                en.render(i).unwrap();
            }
            let frames: Vec<_> = en
                .wins
                .iter()
                .map(|w| w.canvas.as_ref().unwrap().data().to_vec())
                .collect();
            let inputs: Vec<_> = en
                .wins
                .iter()
                .map(|w| {
                    observer
                        .conn
                        .shape_get_rectangles(w.id, shape::SK::INPUT)
                        .unwrap()
                        .reply()
                        .unwrap()
                        .rectangles
                })
                .collect();
            switch(&mut en, false);
            for i in 0..en.wins.len() {
                en.render(i).unwrap();
                let w = &en.wins[i];
                let actual = observer
                    .conn
                    .shape_get_rectangles(w.id, shape::SK::BOUNDING)
                    .unwrap()
                    .reply()
                    .unwrap();
                let canvas = w.canvas.as_ref().unwrap();
                let mut covered = vec![false; (canvas.width() * canvas.height()) as usize];
                for r in actual.rectangles {
                    for y in r.y as usize..r.y as usize + r.height as usize {
                        for x in r.x as usize..r.x as usize + r.width as usize {
                            covered[y * canvas.width() as usize + x] = true;
                        }
                    }
                }
                // Toggling compositor must never change even one client pixel:
                // inset, text and child outer-shadows remain exactly intact.
                assert!(canvas.data() == frames[i], "{} raster changed", w.spec.name);
                for (pixel, covered) in canvas.data().as_chunks::<4>().0.iter().zip(covered) {
                    assert_eq!(
                        pixel[3] == 255,
                        covered,
                        "{} bounding must match fully opaque alpha",
                        w.spec.name
                    );
                }
                assert!(w.bounding_shape.is_some());
                if let Some(id) = w.backdrop {
                    assert!(observer
                        .conn
                        .shape_get_rectangles(id, shape::SK::BOUNDING)
                        .unwrap()
                        .reply()
                        .unwrap()
                        .rectangles
                        .is_empty());
                }
            }
            switch(&mut en, true);
            for i in 0..en.wins.len() {
                en.render(i).unwrap();
                let w = &en.wins[i];
                assert_eq!(w.canvas.as_ref().unwrap().data(), frames[i]);
                assert!(w.bounding_shape.is_none());
                let actual = observer
                    .conn
                    .shape_get_rectangles(w.id, shape::SK::INPUT)
                    .unwrap()
                    .reply()
                    .unwrap()
                    .rectangles;
                let tuples = |rs: &[Rectangle]| {
                    rs.iter()
                        .map(|r| (r.x, r.y, r.width, r.height))
                        .collect::<Vec<_>>()
                };
                assert_eq!(tuples(&actual), tuples(&inputs[i]));
            }
            switch(&mut en, false);
        }
        observer.conn.destroy_window(owner).unwrap();
        for w in en.wins.drain(..).chain(en.cached.drain(..)) {
            en.x.destroy(w);
        }
    }

    #[test]
    fn alpha_region_preserves_opaque_panels_and_excludes_translucent_edges() {
        let mut canvas = Pixmap::new(8, 5).unwrap();
        // Includes disconnected panels and an interior transparent hole.
        for (y, spans) in [
            (0, vec![(2, 6)]),
            (1, vec![(1, 7)]),
            (2, vec![(1, 3), (4, 7)]),
            (3, vec![(1, 7)]),
        ] {
            for (a, b) in spans {
                for x in a..b {
                    canvas.data_mut()[(y * 8 + x) * 4 + 3] = 255;
                }
            }
        }
        // Neither an antialiased edge nor a faint/near-opaque shadow belongs
        // in the uncomposited window's bounding region.
        for (x, alpha) in [(0, 1), (1, 128), (6, 254)] {
            canvas.data_mut()[x * 4 + 3] = alpha;
        }
        let rects = alpha_region(&canvas);
        for y in 0..5 {
            for x in 0..8 {
                let covered = rects.iter().any(|r| {
                    x >= r.x as usize
                        && y >= r.y as usize
                        && x < r.x as usize + r.width as usize
                        && y < r.y as usize + r.height as usize
                });
                assert_eq!(covered, canvas.data()[(y * 8 + x) * 4 + 3] == 255);
            }
        }
        canvas.data_mut().fill(0);
        assert!(alpha_region(&canvas).is_empty());
    }

    #[test]
    fn sparse_uploads_replay_exact_pixels_without_spanning_empty_gaps() {
        let (width, height) = (320, 256);
        let mut src = vec![0u8; width * height * 4];
        let mut retained = src.clone();
        let mut server = src.clone();
        let mut row = Vec::new();
        let mut rects = Vec::new();
        let scan = IRect {
            x0: 0,
            y0: 0,
            x1: width,
            y1: height,
        };
        for value in [255, 37, 0] {
            for (x, y) in [(12, 10), (20, 15), (280, 220)] {
                src[(y * width + x) * 4..(y * width + x + 1) * 4]
                    .copy_from_slice(&[value, 0, 0, value]);
            }
            upload_regions(
                &src,
                &mut retained,
                width,
                scan,
                false,
                &mut row,
                &mut rects,
            );
            assert!(
                rects
                    .iter()
                    .map(|r| (r.x1 - r.x0) * (r.y1 - r.y0))
                    .sum::<usize>()
                    < 256
            );
            for r in &rects {
                for y in r.y0..r.y1 {
                    let range = (y * width + r.x0) * 4..(y * width + r.x1) * 4;
                    server[range.clone()].copy_from_slice(&retained[range]);
                }
            }
            let mut expected = vec![0; src.len()];
            upload_rows(&src, &mut expected, width, scan, true, &mut row);
            assert_eq!(server, expected);
            assert_eq!(retained, expected);
            upload_regions(
                &src,
                &mut retained,
                width,
                scan,
                false,
                &mut row,
                &mut rects,
            );
            assert!(rects.is_empty());
        }
    }

    #[test]
    fn rows_match_pixel_loop_and_damage() {
        let (w, h) = (113, 79);
        let mut src = random(w * h * 4);
        let mut a = vec![0; src.len()];
        let mut b = a.clone();
        let mut row = Vec::new();
        for full in [true, false] {
            let scan = IRect {
                x0: 0,
                y0: 0,
                x1: w,
                y1: h,
            };
            assert_eq!(
                old(&src, &mut a, w, scan, full),
                upload_rows(&src, &mut b, w, scan, full, &mut row)
            );
            assert_eq!(a, b);
        }
        for i in 0..40 {
            src[(i * 67) % (w * h) * 4] ^= 127;
            let scan = IRect {
                x0: i,
                y0: i / 2,
                x1: w - i,
                y1: h - i / 2,
            };
            assert_eq!(
                old(&src, &mut a, w, scan, false),
                upload_rows(&src, &mut b, w, scan, false, &mut row)
            );
            assert_eq!(a, b);
        }
        let empty = IRect {
            x0: 7,
            y0: 0,
            x1: 7,
            y1: h,
        };
        assert_eq!(upload_rows(&src, &mut b, w, empty, false, &mut row), None);
    }

    #[test]
    #[ignore = "microbenchmark: run in release with --ignored --nocapture"]
    fn bench_upload_rows() {
        let (w, h) = (2506, 1370);
        let src = random(w * h * 4);
        let mut dst = vec![0; src.len()];
        let scan = IRect {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        };
        let mut row = Vec::new();
        upload_rows(&src, &mut dst, w, scan, true, &mut row);
        for full in [false, true] {
            let t = Instant::now();
            for _ in 0..40 {
                black_box(old(black_box(&src), black_box(&mut dst), w, scan, full));
            }
            let old_time = t.elapsed();
            let t = Instant::now();
            for _ in 0..40 {
                black_box(upload_rows(
                    black_box(&src),
                    black_box(&mut dst),
                    w,
                    scan,
                    full,
                    &mut row,
                ));
            }
            println!(
                "upload full={full}: old={old_time:?}, rows={:?}, speedup={:.2}x",
                t.elapsed(),
                old_time.as_secs_f64() / t.elapsed().as_secs_f64()
            );
        }
    }
    #[test]
    #[ignore = "requires an isolated X server; run with --ignored --test-threads=1"]
    fn popup_reuse_preserves_ids_input_and_fresh_first_frame() {
        let mut en = Engine {
            app: crate::views::ShellApp::new(),
            x: X::connect().unwrap(),
            cx: Ctx::default(),
            kb: Keyboard::new(),
            wins: vec![],
            cached: vec![],
            msgs: vec![],
            windows_changed: false,
            quit: false,
            next_blink: None,
            timers: vec![],
            hovered_window: None,
            tooltip: super::super::tooltip::Hover::default(),
            tooltip_win: None,
            tooltip_cached: None,
        };
        let observer = X::connect().unwrap();
        for kind in [
            WindowKind::Overlay {
                rect: None,
                close_on_outside: true,
                click_through: false,
            },
            WindowKind::Overlay {
                rect: None,
                close_on_outside: false,
                click_through: true,
            },
            WindowKind::Dialog { rect: None },
        ] {
            let spec = WindowSpec {
                name: "reuse-test".into(),
                kind,
            };
            let mut w = en.x.create::<crate::views::Msg>(&spec).unwrap();
            let id = w.id;
            let catcher = w.catcher;
            for color in [31, 201] {
                en.x.reopen(&mut w, spec.clone()).unwrap();
                assert_eq!(w.id, id);
                assert_eq!(w.catcher, catcher);
                assert!(w.vs.hover.is_none());
                assert!(w.vs.scroll.is_empty());
                w.geom.w = 64;
                w.geom.h = 48;
                w.canvas = Pixmap::new(64, 48);
                w.canvas
                    .as_mut()
                    .unwrap()
                    .fill(tiny_skia::Color::from_rgba8(color, 113, 71, 255));
                en.x.conn
                    .configure_window(id, &ConfigureWindowAux::new().width(64).height(48))
                    .unwrap();
                en.x.upload(&mut w, None).unwrap();
                let expected = w.buf.as_mut().unwrap().bytes().to_vec();
                let image =
                    en.x.conn
                        .get_image(
                            ImageFormat::Z_PIXMAP,
                            w.surface.unwrap().0,
                            0,
                            0,
                            64,
                            48,
                            u32::MAX,
                        )
                        .unwrap()
                        .reply()
                        .unwrap();
                assert_eq!(image.data, expected);
                en.x.map(&mut w).unwrap();
                let image =
                    en.x.conn
                        .get_image(ImageFormat::Z_PIXMAP, id, 0, 0, 64, 48, u32::MAX)
                        .unwrap()
                        .reply()
                        .unwrap();
                assert_eq!(image.data, expected, "fresh pixels before any Expose");
                assert!(
                    en.x.conn
                        .get_window_attributes(id)
                        .unwrap()
                        .reply()
                        .unwrap()
                        .override_redirect
                );
                if matches!(w.spec.kind, WindowKind::Dialog { .. }) {
                    assert_eq!(
                        en.x.conn.get_input_focus().unwrap().reply().unwrap().focus,
                        id
                    );
                }
                if catcher.is_some() {
                    assert_eq!(
                        observer
                            .conn
                            .grab_keyboard(
                                false,
                                observer.root,
                                x11rb::CURRENT_TIME,
                                GrabMode::ASYNC,
                                GrabMode::ASYNC
                            )
                            .unwrap()
                            .reply()
                            .unwrap()
                            .status,
                        GrabStatus::ALREADY_GRABBED
                    );
                }
                en.x.unmap(&mut w);
                assert_eq!(
                    en.x.conn
                        .get_window_attributes(id)
                        .unwrap()
                        .reply()
                        .unwrap()
                        .map_state,
                    MapState::UNMAPPED
                );
                assert_eq!(
                    observer
                        .conn
                        .grab_keyboard(
                            false,
                            observer.root,
                            x11rb::CURRENT_TIME,
                            GrabMode::ASYNC,
                            GrabMode::ASYNC
                        )
                        .unwrap()
                        .reply()
                        .unwrap()
                        .status,
                    GrabStatus::SUCCESS
                );
                observer.conn.ungrab_keyboard(x11rb::CURRENT_TIME).unwrap();
                observer.conn.get_input_focus().unwrap().reply().unwrap();
                w.vs.hover = Some(vec![1]);
                w.vs.scroll.insert("old".into(), 70.0);
                en.x.monitor = Rect {
                    x: 120,
                    y: 80,
                    w: 700,
                    h: 500,
                };
            }
            if let Some(catcher) = catcher {
                let g = en.x.conn.get_geometry(catcher).unwrap().reply().unwrap();
                assert_eq!((g.x, g.y, g.width, g.height), (120, 80, 700, 500));
            }
            en.x.destroy(w);
        }
        // Exercise the actual cache, including eviction and release of SHM.
        for n in 0..15 {
            let mut w =
                en.x.create::<crate::views::Msg>(&WindowSpec {
                    name: format!("bounded-{n}"),
                    kind: WindowKind::Overlay {
                        rect: None,
                        close_on_outside: false,
                        click_through: true,
                    },
                })
                .unwrap();
            w.canvas = Pixmap::new(1, 1);
            w.buf = Some(en.x.alloc_buf(4));
            en.wins.push(w);
            en.sync_windows().unwrap();
            assert!(en.cached.len() <= 12);
            assert!(en
                .cached
                .iter()
                .all(|w| w.buf.is_none() && w.canvas.is_none()));
        }
        for side in ["left", "top"] {
            let (result, _) = en.app.on_command(&["bar".into(), side.into()]);
            result.unwrap();
            for name in ["calendar", "app_launcher", "tray_menu", "wallpapers"] {
                let mut ids = vec![];
                for _ in 0..2 {
                    let (result, _) = en.app.on_command(&["open".into(), name.into()]);
                    result.unwrap();
                    en.sync_windows().unwrap();
                    let i = en.wins.iter().position(|w| w.spec.name == name).unwrap();
                    en.render(i).unwrap();
                    ids.push(en.wins[i].id);
                    let (result, _) = en.app.on_command(&["close".into(), name.into()]);
                    result.unwrap();
                    en.sync_windows().unwrap();
                }
                assert_eq!(ids[0], ids[1]);
            }
        }
        for topic in ["osd", "lock_osd", "notifications"] {
            let name = if topic == "notifications" {
                "notifications_popup"
            } else {
                topic
            };
            let mut ids = Vec::new();
            for _ in 0..2 {
                en.app.on_topic(
                    topic,
                    &serde_json::json!({"popups": [{"id": 1, "summary": "test"}]}),
                );
                en.sync_windows().unwrap();
                let i = en.wins.iter().position(|w| w.spec.name == name).unwrap();
                en.render(i).unwrap();
                let w = &en.wins[i];
                ids.push(w.id);
                assert!(w.catcher.is_none());
                assert!(w.previous_focus.is_none());
                let shape =
                    en.x.conn
                        .shape_get_rectangles(w.id, shape::SK::INPUT)
                        .unwrap()
                        .reply()
                        .unwrap();
                assert!(!shape.rectangles.is_empty());
                if topic == "notifications" {
                    en.app.on_topic(topic, &serde_json::json!({"popups": []}));
                } else {
                    en.app.on_timer(topic);
                }
                en.sync_windows().unwrap();
            }
            assert_eq!(ids[0], ids[1]);
        }
        for w in en.wins.drain(..).chain(en.cached.drain(..)) {
            en.x.destroy(w);
        }
    }

    #[test]
    #[ignore = "requires an isolated X server; run with --ignored --test-threads=1"]
    fn input_burst_keeps_every_edit_before_a_paint() {
        let x = X::connect().unwrap();
        let spec = WindowSpec {
            name: "input-burst-test".into(),
            kind: WindowKind::Dialog {
                rect: Some(Rect {
                    x: 0,
                    y: 0,
                    w: 128,
                    h: 96,
                }),
            },
        };
        let mut w = x.create(&spec).unwrap();
        w.tree = Some(super::super::input(
            "test",
            "",
            "",
            |s| crate::views::Msg::Input("test", s),
            None,
        ));
        w.vs.focus = Some("test".into());
        let mut en = Engine {
            app: crate::views::ShellApp::new(),
            x,
            cx: Ctx::default(),
            kb: Keyboard::new(),
            wins: vec![w],
            cached: Vec::new(),
            msgs: Vec::new(),
            windows_changed: false,
            quit: false,
            next_blink: None,
            timers: Vec::new(),
            hovered_window: None,
            tooltip: super::super::tooltip::Hover::default(),
            tooltip_win: None,
            tooltip_cached: None,
        };
        let setup = en.x.conn.setup();
        let first = setup.min_keycode;
        let mapping =
            en.x.conn
                .get_keyboard_mapping(first, setup.max_keycode - first + 1)
                .unwrap()
                .reply()
                .unwrap();
        let mut edits = Vec::new();
        for sym in [b'b' as u32, b'u' as u32, b'r' as u32, b'p' as u32, 0xff08] {
            let code = mapping
                .keysyms
                .chunks(mapping.keysyms_per_keycode as usize)
                .position(|syms| syms[0] == sym)
                .unwrap() as u8
                + first;
            en.key_press(0, code, 0);
            match en.msgs.pop().unwrap() {
                crate::views::Msg::Input(_, text) => edits.push(text),
                _ => panic!("expected an input edit"),
            }
        }
        assert_eq!(edits, ["b", "bu", "bur", "burp", "bur"]);
        assert_eq!(en.wins[0].vs.cursor.get("test"), Some(&3));
        en.x.destroy(en.wins.remove(0));
    }

    #[test]
    #[ignore = "requires an isolated X server; run with --ignored --test-threads=1"]
    fn expose_replays_pixels_without_invalidating_paint() {
        let mut x = X::connect().unwrap();
        let spec = WindowSpec {
            name: "expose-test".into(),
            kind: WindowKind::Overlay {
                rect: Some(Rect {
                    x: 0,
                    y: 0,
                    w: 128,
                    h: 96,
                }),
                close_on_outside: false,
                click_through: false,
            },
        };
        let mut w = x.create::<()>(&spec).unwrap();
        x.map(&mut w).unwrap();
        w.canvas = Pixmap::new(w.geom.w, w.geom.h);
        w.canvas
            .as_mut()
            .unwrap()
            .fill(tiny_skia::Color::from_rgba8(71, 113, 201, 255));
        w.need_paint = false;
        w.last_hash = Some(123);
        x.upload(&mut w, None).unwrap();
        assert!(
            w.buf.is_some(),
            "the frame is ready before the first Expose"
        );
        let ev = ExposeEvent {
            response_type: EXPOSE_EVENT,
            sequence: 0,
            window: w.id,
            x: 0,
            y: 0,
            width: w.geom.w as u16,
            height: w.geom.h as u16,
            count: 0,
        };
        x.expose(&mut w, &ev).unwrap();
        let expected = w.buf.as_mut().unwrap().bytes().to_vec();
        x.conn.clear_area(false, w.id, 0, 0, 128, 96).unwrap();
        x.expose(&mut w, &ev).unwrap();
        let actual = x
            .conn
            .get_image(ImageFormat::Z_PIXMAP, w.id, 0, 0, 128, 96, u32::MAX)
            .unwrap()
            .reply()
            .unwrap();
        assert_eq!(actual.data, expected);
        // Exercise sparse partial uploads against a real server too, including
        // erasing pixels, so retained SHM and packed PutImage stay equivalent.
        for value in [255, 0] {
            for (px, py) in [(12, 10), (20, 15), (110, 80)] {
                let offset = (py * w.geom.w as usize + px) * 4;
                w.canvas.as_mut().unwrap().data_mut()[offset..offset + 4]
                    .copy_from_slice(&[value, 0, 0, value]);
            }
            x.upload(
                &mut w,
                Some(IRect {
                    x0: 0,
                    y0: 0,
                    x1: 128,
                    y1: 96,
                }),
            )
            .unwrap();
            let actual = x
                .conn
                .get_image(ImageFormat::Z_PIXMAP, w.id, 0, 0, 128, 96, u32::MAX)
                .unwrap()
                .reply()
                .unwrap();
            assert_eq!(actual.data, w.buf.as_mut().unwrap().bytes());
        }
        assert!(!w.need_paint);
        assert_eq!(w.last_hash, Some(123));
        w.geom.w += 1;
        x.expose(&mut w, &ev).unwrap();
        assert!(w.need_paint, "resized canvases must be repainted");
        x.destroy(w);
    }

    #[test]
    #[ignore = "microbenchmark: requires isolated X server and release mode"]
    fn bench_expose() {
        let mut x = X::connect().unwrap();
        let spec = WindowSpec {
            name: "expose-bench".into(),
            kind: WindowKind::Overlay {
                rect: Some(Rect {
                    x: 0,
                    y: 0,
                    w: 640,
                    h: 900,
                }),
                close_on_outside: false,
                click_through: false,
            },
        };
        let mut w = x.create::<()>(&spec).unwrap();
        x.map(&mut w).unwrap();
        let tree = crate::ui::column::<()>(
            (0..30)
                .map(|i| crate::ui::text(format!("Launcher item {i}")))
                .collect(),
        );
        let vs = ViewState::default();
        let mut cx = Ctx::default();
        let node = Layouter::new(&mut cx, &vs).layout(&tree, 640.0, 900.0);
        let mut pm = Pixmap::new(640, 900).unwrap();
        Painter::new(&mut cx, &vs).paint_root(&tree, &node, &mut pm);
        w.canvas = Some(pm);
        x.upload(&mut w, None).unwrap();
        let t = Instant::now();
        for _ in 0..30 {
            let node = Layouter::new(&mut cx, &vs).layout(&tree, 640.0, 900.0);
            let pm = w.canvas.as_mut().unwrap();
            pm.data_mut().fill(0);
            Painter::new(&mut cx, &vs).paint_root(&tree, &node, pm);
            w.full_upload = true;
            x.upload(&mut w, None).unwrap();
        }
        let old = t.elapsed();
        let ev = ExposeEvent {
            response_type: EXPOSE_EVENT,
            sequence: 0,
            window: w.id,
            x: 0,
            y: 0,
            width: 640,
            height: 900,
            count: 0,
        };
        let t = Instant::now();
        for _ in 0..30 {
            x.expose(&mut w, &ev).unwrap();
        }
        let new = t.elapsed();
        println!(
            "Expose 640x900: repaint/upload={old:?}, replay={new:?}, speedup={:.2}x",
            old.as_secs_f64() / new.as_secs_f64()
        );
        x.destroy(w);
    }
}
