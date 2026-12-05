//! Workspace switches that tell picom which way to slide.
//!
//! i3 switches by unmapping the old workspace's windows and mapping the new
//! ones; picom only sees `hide`/`show` and cannot know the direction. Before
//! sending the i3 command we write `_AYLUR_WS_DIR` (CARDINAL, 0 = towards a
//! higher number, 1 = towards a lower one) on the client windows that are about
//! to be hidden or shown. picom tracks properties used in its rules, so
//! `_AYLUR_WS_DIR@ = 1` (`@`: on the client window, not i3's frame) picks the reversed slide in picom.conf.
//!
//! `aylur-shell workspace <N|next|prev|next_on_output|prev_on_output>
//! [--move|--send] [--dry-run]`. The CLI goes through the daemon socket (its X
//! connection is kept open); without a daemon it does the same work directly.

use serde_json::Value;
use std::sync::Mutex;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub const ATOM: &str = "_AYLUR_WS_DIR";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    /// Towards a higher number: new windows come from the right.
    Forward = 0,
    /// Towards a lower number: new windows come from the left.
    Backward = 1,
}

impl Dir {
    /// None when nothing moves. Named workspaces (num -1) count as lowest.
    pub fn between(from: i64, to: i64) -> Option<Self> {
        match to.cmp(&from) {
            std::cmp::Ordering::Greater => Some(Self::Forward),
            std::cmp::Ordering::Less => Some(Self::Backward),
            std::cmp::Ordering::Equal => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Number(i64),
    /// current ± 1 by number, clamped to 1..=10 (same as the swipes).
    Next,
    Prev,
    /// i3's own next/prev_on_output: the neighbour on this output, wrapping.
    NextOnOutput,
    PrevOnOutput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `workspace X`
    Switch,
    /// `move container to workspace X, workspace X` (the window and focus go).
    Move,
    /// `move container to workspace X` (only the window goes).
    Send,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub target: Target,
    pub mode: Mode,
    pub dry_run: bool,
}

const USAGE: &str =
    "usage: workspace <N|next|prev|next_on_output|prev_on_output> [--move|--send] [--dry-run]";

impl Request {
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut target = None;
        let mut mode = Mode::Switch;
        let mut dry_run = false;
        for &arg in args {
            match arg {
                "--move" if mode == Mode::Switch => mode = Mode::Move,
                "--send" if mode == Mode::Switch => mode = Mode::Send,
                "--dry-run" => dry_run = true,
                _ if target.is_none() => {
                    target = Some(match arg {
                        "next" => Target::Next,
                        "prev" => Target::Prev,
                        "next_on_output" => Target::NextOnOutput,
                        "prev_on_output" => Target::PrevOnOutput,
                        n => match n.parse::<i64>() {
                            Ok(n) if n >= 1 => Target::Number(n),
                            _ => return Err(USAGE.into()),
                        },
                    })
                }
                _ => return Err(USAGE.into()),
            }
        }
        Ok(Self {
            target: target.ok_or(USAGE)?,
            mode,
            dry_run,
        })
    }
}

/// One workspace from the i3 tree, in i3's order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Workspace {
    pub num: i64,
    pub output: String,
    pub visible: bool,
    pub focused: bool,
    /// X ids of the client windows, tiling and floating.
    pub windows: Vec<u32>,
}

fn children(node: &Value) -> impl Iterator<Item = &Value> {
    ["nodes", "floating_nodes"]
        .into_iter()
        .filter_map(|k| node[k].as_array())
        .flatten()
}

fn collect(node: &Value, windows: &mut Vec<u32>, focused: &mut bool) {
    if let Some(w) = node["window"].as_u64().and_then(|w| u32::try_from(w).ok()) {
        windows.push(w);
    }
    *focused |= node["focused"] == true;
    for child in children(node) {
        collect(child, windows, focused);
    }
}

/// Workspaces of every real output (skips `__i3` and its scratchpad). The
/// visible one is the first in its content container's focus stack.
pub fn workspaces(tree: &Value) -> Vec<Workspace> {
    let mut out = Vec::new();
    for output in children(tree).filter(|o| o["type"] == "output" && o["name"] != "__i3") {
        let name = output["name"].as_str().unwrap_or_default();
        for content in children(output).filter(|c| c["type"] == "con") {
            let shown = content["focus"][0].as_u64();
            for ws in children(content).filter(|w| w["type"] == "workspace") {
                let mut w = Workspace {
                    num: ws["num"].as_i64().unwrap_or(-1),
                    output: name.to_owned(),
                    visible: shown.is_some() && ws["id"].as_u64() == shown,
                    ..Workspace::default()
                };
                w.focused = ws["focused"] == true;
                for child in children(ws) {
                    collect(child, &mut w.windows, &mut w.focused);
                }
                out.push(w);
            }
        }
    }
    out
}

/// What to write and what to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub from: i64,
    pub to: i64,
    pub command: String,
    pub marks: Vec<(u32, Dir)>,
}

/// Resolve the target: (number, index in `wss` if it exists, i3 argument).
fn resolve(
    wss: &[Workspace],
    current: Option<usize>,
    target: Target,
) -> Option<(i64, Option<usize>, String)> {
    let by_num = |n: i64| {
        (
            n,
            wss.iter().position(|w| w.num == n),
            format!("number {n}"),
        )
    };
    match target {
        Target::Number(n) => Some(by_num(n)),
        Target::Next | Target::Prev => {
            let num = current.map_or(-1, |i| wss[i].num);
            let swipe = if target == Target::Next {
                super::gestures::Direction::Next
            } else {
                super::gestures::Direction::Previous
            };
            swipe.target(num).map(by_num)
        }
        Target::NextOnOutput | Target::PrevOnOutput => {
            let cur = current?;
            let same: Vec<usize> = (0..wss.len())
                .filter(|&i| wss[i].output == wss[cur].output)
                .collect();
            let at = same.iter().position(|&i| i == cur)?;
            let len = same.len();
            let (idx, arg) = if target == Target::NextOnOutput {
                (same[(at + 1) % len], "next_on_output")
            } else {
                (same[(at + len - 1) % len], "prev_on_output")
            };
            Some((wss[idx].num, Some(idx), arg.to_owned()))
        }
    }
}

pub fn command(arg: &str, mode: Mode) -> String {
    match mode {
        Mode::Switch => format!("workspace {arg}"),
        Mode::Move => format!("move container to workspace {arg}, workspace {arg}"),
        Mode::Send => format!("move container to workspace {arg}"),
    }
}

/// None when there is nothing to do (next/prev at the edges, or no workspace).
pub fn plan(wss: &[Workspace], target: Target, mode: Mode) -> Option<Plan> {
    let current = wss.iter().position(|w| w.focused);
    let (to, existing, arg) = resolve(wss, current, target)?;
    let from = current.map_or(-1, |i| wss[i].num);
    let mut marks = Vec::new();
    let mut mark = |windows: &[u32], from: i64| {
        if let Some(dir) = Dir::between(from, to) {
            marks.extend(windows.iter().map(|&w| (w, dir)));
        }
    };
    if mode == Mode::Send {
        // Only the focused window leaves; it is the one that gets hidden.
        if let Some(i) = current {
            mark(&wss[i].windows, from);
        }
    } else {
        // Whichever visible workspace shares the target's output gets hidden;
        // which one that is depends on i3's output assignments, so mark each
        // visible workspace relative to its own number.
        for w in wss.iter().filter(|w| w.visible && w.num != to) {
            mark(&w.windows, w.num);
        }
        // The target's windows come in relative to what its output shows now.
        if let Some(t) = existing.filter(|&t| !wss[t].visible) {
            let shown = wss.iter().find(|w| w.visible && w.output == wss[t].output);
            mark(&wss[t].windows, shown.map_or(from, |w| w.num));
        }
    }
    Some(Plan {
        from,
        to,
        command: command(&arg, mode),
        marks,
    })
}

struct Xprop {
    conn: RustConnection,
    atom: Atom,
}

impl Xprop {
    fn connect() -> Result<Self, String> {
        let (conn, _) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let atom = conn
            .intern_atom(false, ATOM.as_bytes())
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?
            .atom;
        Ok(Self { conn, atom })
    }

    fn write(&self, marks: &[(u32, Dir)]) -> Result<(), Box<dyn std::error::Error>> {
        for &(window, dir) in marks {
            self.conn.change_property32(
                PropMode::REPLACE,
                window,
                self.atom,
                AtomEnum::CARDINAL,
                &[dir as u32],
            )?;
        }
        // Round trip: once this returns the server has applied every change and
        // queued picom's PropertyNotify, so they reach picom before i3's
        // map/unmap. A flush alone would not guarantee that ordering.
        self.conn.get_input_focus()?.reply()?;
        // BadWindow for clients that closed meanwhile arrives as an event.
        while self.conn.poll_for_event()?.is_some() {}
        Ok(())
    }
}

static X: Mutex<Option<Xprop>> = Mutex::new(None);

/// Write the marks over a connection kept for the life of the process.
fn write_marks(marks: &[(u32, Dir)]) -> Result<(), String> {
    if marks.is_empty() {
        return Ok(());
    }
    let mut x = X.lock().unwrap_or_else(|e| e.into_inner());
    if x.is_none() {
        *x = Some(Xprop::connect()?);
    }
    let result = x.as_ref().map_or(Ok(()), |x| x.write(marks));
    result.map_err(|e| {
        *x = None; // reconnect next time
        e.to_string()
    })
}

/// Mark the windows and run the i3 command. Returns the plan (None = no-op).
pub fn switch(req: Request) -> Result<Option<Plan>, String> {
    let tree = super::i3::tree()?;
    let Some(plan) = plan(&workspaces(&tree), req.target, req.mode) else {
        return Ok(None);
    };
    // A failed mark only costs the direction of the slide: still switch.
    if let Err(e) = write_marks(&plan.marks) {
        eprintln!("aylur-shell: workspace: {ATOM}: {e}");
    }
    if !req.dry_run {
        super::i3::run_command(&plan.command)?;
    }
    Ok(Some(plan))
}

/// `workspace ...` from the IPC socket or the bar.
pub fn command_args(args: &[&str]) -> Result<(), String> {
    switch(Request::parse(args)?).map(drop)
}

/// Human-readable plan for --dry-run.
pub fn describe(plan: Option<&Plan>) -> String {
    let Some(p) = plan else {
        return "nothing to do".into();
    };
    let mut out = format!("{} -> {}: {}", p.from, p.to, p.command);
    for (w, d) in &p.marks {
        out.push_str(&format!("\n{ATOM} 0x{w:x} = {}", *d as u32));
    }
    out
}

/// CLI entry. --dry-run always runs here (marks only, prints the plan);
/// otherwise the daemon does it, or this process if no daemon is running.
pub fn client(args: &[String]) -> Result<Option<String>, String> {
    let words: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    let req = Request::parse(&words)?;
    if !req.dry_run {
        if let Some(reply) = crate::ipc::try_daemon(args) {
            return reply;
        }
    }
    let start = std::time::Instant::now();
    let plan = switch(req)?;
    let took = start.elapsed().as_secs_f64() * 1000.0;
    Ok(req
        .dry_run
        .then(|| format!("{}\n({took:.2} ms, own X and i3 connections)", describe(plan.as_ref()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ws(num: i64, output: &str, visible: bool, focused: bool, windows: &[u32]) -> Workspace {
        Workspace {
            num,
            output: output.into(),
            visible,
            focused,
            windows: windows.to_vec(),
        }
    }

    #[test]
    fn parses_targets_and_flags() {
        let p = |a: &[&str]| Request::parse(a);
        assert_eq!(
            p(&["3"]),
            Ok(Request {
                target: Target::Number(3),
                mode: Mode::Switch,
                dry_run: false
            })
        );
        assert_eq!(
            p(&["next", "--move"]),
            Ok(Request {
                target: Target::Next,
                mode: Mode::Move,
                dry_run: false
            })
        );
        assert_eq!(
            p(&["--dry-run", "prev_on_output", "--send"]),
            Ok(Request {
                target: Target::PrevOnOutput,
                mode: Mode::Send,
                dry_run: true
            })
        );
        assert_eq!(p(&["prev"]).unwrap().target, Target::Prev);
        assert_eq!(p(&["next_on_output"]).unwrap().target, Target::NextOnOutput);
        for bad in [
            &[][..],
            &["0"],
            &["-2"],
            &["x"],
            &["1", "2"],
            &["1", "--move", "--send"],
            &["1", "--bogus"],
        ] {
            assert!(p(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn direction_follows_numbers() {
        assert_eq!(Dir::between(3, 4), Some(Dir::Forward));
        assert_eq!(Dir::between(4, 3), Some(Dir::Backward));
        assert_eq!(Dir::between(2, 2), None);
        assert_eq!(Dir::between(-1, 1), Some(Dir::Forward)); // from a named one
    }

    #[test]
    fn builds_i3_commands() {
        assert_eq!(command("number 4", Mode::Switch), "workspace number 4");
        assert_eq!(
            command("number 10", Mode::Move),
            "move container to workspace number 10, workspace number 10"
        );
        assert_eq!(
            command("number 2", Mode::Send),
            "move container to workspace number 2"
        );
        assert_eq!(
            command("next_on_output", Mode::Switch),
            "workspace next_on_output"
        );
    }

    #[test]
    fn marks_current_and_target_with_the_same_direction() {
        let wss = [
            ws(1, "eDP", false, false, &[10]),
            ws(3, "eDP", true, true, &[30, 31]),
            ws(5, "eDP", false, false, &[50]),
        ];
        let up = plan(&wss, Target::Number(5), Mode::Switch).unwrap();
        assert_eq!((up.from, up.to), (3, 5));
        assert_eq!(up.command, "workspace number 5");
        assert_eq!(
            up.marks,
            vec![(30, Dir::Forward), (31, Dir::Forward), (50, Dir::Forward)]
        );
        let down = plan(&wss, Target::Number(1), Mode::Switch).unwrap();
        assert_eq!(
            down.marks,
            vec![
                (30, Dir::Backward),
                (31, Dir::Backward),
                (10, Dir::Backward)
            ]
        );
        // A new (empty) workspace: only the old windows leave.
        let new = plan(&wss, Target::Number(7), Mode::Move).unwrap();
        assert_eq!(
            new.command,
            "move container to workspace number 7, workspace number 7"
        );
        assert_eq!(new.marks, vec![(30, Dir::Forward), (31, Dir::Forward)]);
        // Same workspace: nothing slides.
        assert!(plan(&wss, Target::Number(3), Mode::Switch)
            .unwrap()
            .marks
            .is_empty());
    }

    #[test]
    fn next_prev_are_clamped_like_the_swipes() {
        let at = |n: i64| [ws(n, "eDP", true, true, &[1])];
        assert_eq!(
            plan(&at(4), Target::Next, Mode::Switch).unwrap().command,
            "workspace number 5"
        );
        assert_eq!(
            plan(&at(4), Target::Prev, Mode::Switch).unwrap().marks,
            vec![(1, Dir::Backward)]
        );
        assert_eq!(plan(&at(1), Target::Prev, Mode::Switch), None);
        assert_eq!(plan(&at(10), Target::Next, Mode::Switch), None);
        assert_eq!(plan(&at(-1), Target::Next, Mode::Switch), None);
    }

    #[test]
    fn on_output_wraps_within_the_output() {
        let wss = [
            ws(1, "eDP", false, false, &[1]),
            ws(2, "eDP", true, true, &[2]),
            ws(4, "eDP", false, false, &[4]),
            ws(7, "HDMI", true, false, &[7]),
        ];
        let next = plan(&wss, Target::NextOnOutput, Mode::Switch).unwrap();
        assert_eq!(
            (next.to, next.command.as_str()),
            (4, "workspace next_on_output")
        );
        // ws 7 is visible on the other output: it is marked relative to itself.
        assert_eq!(
            next.marks,
            vec![(2, Dir::Forward), (7, Dir::Backward), (4, Dir::Forward)]
        );
        let mut last = wss.clone();
        last[1].focused = false;
        last[2].focused = true;
        assert_eq!(
            plan(&last, Target::NextOnOutput, Mode::Switch).unwrap().to,
            1
        ); // wraps
        assert_eq!(
            plan(&wss, Target::PrevOnOutput, Mode::Switch).unwrap().to,
            1
        );
    }

    #[test]
    fn target_on_another_output_compares_with_what_it_shows() {
        // Focus on 2 (eDP), 7 visible on HDMI, going to hidden 9 on HDMI.
        let wss = [
            ws(2, "eDP", true, true, &[2]),
            ws(7, "HDMI", true, false, &[7]),
            ws(9, "HDMI", false, false, &[9]),
        ];
        let p = plan(&wss, Target::Number(9), Mode::Switch).unwrap();
        assert_eq!(
            p.marks,
            vec![(2, Dir::Forward), (7, Dir::Forward), (9, Dir::Forward)]
        );
        // Going to 6 from 7 on HDMI is backwards even though 6 > 2.
        let wss = [
            ws(2, "eDP", true, true, &[2]),
            ws(6, "HDMI", false, false, &[6]),
            ws(7, "HDMI", true, false, &[7]),
        ];
        let p = plan(&wss, Target::Number(6), Mode::Switch).unwrap();
        assert_eq!(
            p.marks,
            vec![(2, Dir::Forward), (7, Dir::Backward), (6, Dir::Backward)]
        );
    }

    #[test]
    fn send_marks_only_the_current_workspace() {
        let wss = [
            ws(3, "eDP", true, true, &[30]),
            ws(5, "eDP", false, false, &[50]),
        ];
        let p = plan(&wss, Target::Number(1), Mode::Send).unwrap();
        assert_eq!(p.command, "move container to workspace number 1");
        assert_eq!(p.marks, vec![(30, Dir::Backward)]);
    }

    #[test]
    fn reads_workspaces_from_the_i3_tree() {
        let tree = json!({"type": "root", "nodes": [
            {"type": "output", "name": "__i3", "nodes": [{"type": "con", "focus": [1], "nodes": [
                {"type": "workspace", "id": 1, "num": -1, "nodes": [{"window": 99}]}]}]},
            {"type": "output", "name": "eDP-1", "nodes": [
                {"type": "dockarea", "nodes": [{"window": 5}]},
                {"type": "con", "name": "content", "focus": [20, 10], "nodes": [
                    {"type": "workspace", "id": 10, "num": 1, "nodes": [
                        {"window": 100, "focused": true, "nodes": []}]},
                    {"type": "workspace", "id": 20, "num": 2, "nodes": [
                        {"window": null, "nodes": [{"window": 200}, {"window": 201}]}],
                        "floating_nodes": [{"type": "floating_con", "nodes": [{"window": 202}]}]}]}]}]});
        assert_eq!(
            workspaces(&tree),
            vec![
                ws(1, "eDP-1", false, true, &[100]),
                ws(2, "eDP-1", true, false, &[200, 201, 202])
            ]
        );
    }
}
