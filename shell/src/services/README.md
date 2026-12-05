# Service port contracts

All original topics keep their field names, types, units, ordering and limits.
`number` below means a JSON number; nullable fields are explicitly marked `?`.

| Topic | JSON shape |
| --- | --- |
| `wm` | `{workspaces:[{id:number,windows:number}],active:number,active_empty:bool,mode:string}` (workspaces 1–5) |
| `volume` | `{level:number,icon:string,muted:bool,type_icon:string,mute:{state:"on"\|"off",icon:string}}` |
| `sys` | `{cpu:number,ram:number,ram_used:string,ram_total:string,disk:number,disk_used:string,disk_total:string,uptime:string,clock:{hour:string,minutes:string,date:string,panel:string},network:{type:"none"\|"wifi"\|"wired",iface:string,icon:string,style:string,label:string,rx:string,tx:string}}` |
| `notifications` | `{dnd:{enabled:bool,state:"on"\|"off",icon:string},count:number,icon:string,notifications:[Notification],popups:[Notification]}` |
| `media` | `{preferred:Player,players:[Player]}`; preferred is an empty/default Player when none exist |
| `media_positions` | `{[playerName]:{position:number,positionStr:string,length:number,lengthStr:string}}` (seconds, rounded) |
| `apps` | `[{name:string,desktop:string,description:string?,icon:string}]` |
| `wallpapers` | `{dir:string,count:number,rows:[[{index:number,name:string,thumb:string,active:bool}]]}` (three columns) |
| `clipboard` | `{count:number,items:[{id:number,kind:"TXT"\|"URL"\|"HEX"\|"IMG",icon:string,preview:string,meta:string,pinned:bool}]}` |
| `display` | `{output:string,current:string,modes:[{index:number,res:string,current:bool,w:string,h:string}],auto:{available:bool,enabled:bool}}` (w/h are CSS pixel strings) |
| `keyboard` | `{layout:string,short:string,layouts:[{index:number,code:string,name:string,active:bool}],caps:bool,num:bool}` |
| `weather` | `null` or `{city:string,temp:number,feels_like:number,code:number,is_day:bool,description:string,icon:string,updated:number}` (see below) |

Weather (`services/weather.rs`, `views/weather.rs`): Open-Meteo `/v1/forecast`
`current=temperature_2m,apparent_temperature,weather_code,is_day` for one city
(Ciudad de México, 19.4326/-99.1332). `temp`/`feels_like` are rounded °C, `code`
is the WMO code, `description` its Spanish text and `icon` a day/night
nf-md-weather glyph; `updated` is the fetch time (Unix seconds). The request
runs `curl -fsS` (connect 8 s, total 20 s) on the service thread: no HTTP/TLS
crate is linked and curl is already installed by install.sh. Schedule: startup,
every 15 min (wall clock re-checked every 5 min, so a resume from suspend
catches up), and `weather refresh` over IPC (the card's icon button; queued
clicks collapse). Failures back off 30 s → 15 min and, while failing, a new
default route (`/proc/net/route`, `/proc/net/ipv6_route`, read every 10 s)
retries immediately. The last good topic is cached in `bar-daemon/weather.json`
and published at startup if younger than 6 h; once the shown value is 6 h old
and a fetch fails, `null` is published. `null` hides the card (no error text).
`cargo test weather` covers parsing of a sample response, WMO mapping and the
backoff; `cargo run --release --example weather` writes the calendar with the
card (clear night, rain, storm, no data) at 1x and 1.6x to `target/shots/weather/`.

`sys` additionally contains `battery: null` when no system battery is present,
or `battery: {name:string,percent:number,status:string,on_ac:bool,seconds_remaining:number?}`.
Status preserves sysfs (`Charging`, `Discharging`, `Full`, `Not charging`, or
`Unknown`). `Not charging` at a charge limit is normal, with no time estimate.
Percent is clamped to 0–100. Time is seconds until empty while discharging or
until `energy_full` / `charge_full` while charging (not the configured charge
limit); missing measurements or zero rate produce null. Energy/power is preferred,
with charge/current as fallback, using matching sysfs units.

At startup the sys thread probes `/sys/class/power_supply` for a system battery
(`type=Battery`, `scope!=Device`). Without one, battery stays null and no uevent
socket is opened; attaching the first system battery then requires restarting
the shell. A battery with `present=0` or unreadable capacity still enables monitoring.
When enabled, the existing sys thread reads power supplies every two seconds.
It also polls a nonblocking libc `NETLINK_KOBJECT_UEVENT` socket (multicast group 1)
and immediately resamples on `SUBSYSTEM=power_supply`, including AC changes.
No extra thread or dependency is used. If the socket cannot be opened/bound,
the same two-second polling remains. Only `type=Battery`, `scope!=Device`,
present entries with readable capacity qualify; the first in name order is used
when multiple system batteries exist. `on_ac` is true if any `type=Mains` supply
is online (e.g. ACAD); ucsi/USB sources are ignored. Hot removal publishes null.

Reproduce injected 80% Not charging, 15% Discharging and 50% Charging renders:
`cargo run --release --example battery_shots`. PNGs for both bar orientations
and their date menus go to `target/battery-shots/`, alongside injected JSON.
Sources: upstream `8e90260^`, `.config/eww/scripts/myshell/battery.js`,
`yuck/widgets/{bar_widgets,sysprogress}.yuck`, and `scss/windows/datemenu.scss`.
Aylur's battery.js glyphs, hover-revealed percent and bar success colors are
retained; the low threshold is <20% while discharging. The date ring follows
CPU/RAM/disk, with the original 7px counterclockwise arc, 1.3em icon, 3.4em
minimum box and accent/red colors. Without a battery no element is inserted.

Notification = `{id:number,app_name:string,app_icon:string,summary:string,body:string,actions:[{id:string,label:string,index:number}],time:{hour:string,minute:string},image:string?}`.

Player = `{busName:string,name:string,icon:string,artist:string,title:string,cover:string,status:string,canNext:bool,canPrev:bool,canPlay:bool,shuffle:bool?,loop:string?,volume:number,length:number,lengthStr:string}`.
Volume is percent; unknown volume/length is -1. Covers remain local file paths.

Additional events are fully documented on `bus::TOPICS` in ../bus.rs:

- `osd`: `{"kind":"volume","seq":1}`.
- `lock_osd`: `{"caps":true,"num":false,"seq":1}`.
- `screen`: `{"width":1920,"height":1080,"seq":1}`.
- `wallpaper_background`: `{"path":"/home/user/.config/eww/assets/wallpaper.png","seq":1}`.

The UI owns visibility, position, OSD expiry (2000ms volume / 1200ms lock),
compositor readiness, and full-screen expose after resizing (the old VM
workaround waited 1200ms). It must ignore lock OSD until a bar exists. Only Caps
Lock transitions trigger lock OSD, matching the existing daemon; Num Lock stays
in the keyboard payload. `screen` arrives 800ms after the last RandR size change;
wallpaper repaint remains backend work. Events are coalesced to the latest value.

IPC dispatches volume, notify, player, apps, wallpaper, clipboard, display,
keyboard and i3 on client threads. Window commands (`bar`, `toggle`, `open`,
`close`, `close-all`) wait for `App::on_command` through `bus::command`. The empty
ShellApp rejects those commands until views replace it. Before toggling menus,
views should call `apps::query("")`, `wallpaper::refresh()`,
`clipboard::reset_query()` or `display::refresh()` as appropriate. For bar
commands the UI selects the position, calls `i3::set_bar_gaps`, and remembers
explicit choices/toggles with `i3::remember_bar_position`; `bar default` uses
`i3::saved_bar_position` or its fallback without overwriting it. As before, a
failure to set gaps can be logged without preventing the bar from opening.

Socket paths: `$XDG_RUNTIME_DIR/aylur-shell.sock`, or
`/tmp/aylur-shell-<uid>.sock`. Clients use the old retry intervals (250ms;
40 retries for bar, 4 otherwise). `dump <topic>` queries the running process's
`bus::last` and returns raw JSON; unpublished/unknown topics report an error.
No `listen`, hub subscribers, eww processes or eww stdout relays remain.

Existing cache paths under `$XDG_CACHE_HOME/bar-daemon` (or
`~/.cache/bar-daemon`) are retained, including `bar-position`, notification
history, clipboard pins and thumbnails. Launcher background generation still
writes the legacy `eww/assets/wallpaper.png` asset, but emits an invalidation
event rather than reloading eww CSS. Pulse and notification server identities
now report aylur-shell.

Performance changes:

- No JSON socket relays/stdout fan-out for services → UI; the existing bus
  coalesces values and wakes the UI through its pipe.
- No eww clients, daemon pings, compositor polling or per-key OSD sleeper threads
  in services; OSD expiry belongs to the UI event loop.
- Cache lowercase app names for sorting and per-keystroke ranking.
- Position sampling reads track length directly rather than building the full
  Player JSON (artists, cover, capabilities, etc.) for each player every second.
- Clipboard preview truncation checks at most 141 Unicode characters instead of
  counting the full flattened selection again.

The sys sampler retains its two-second cadence and battery uevent wakeups.
`/proc/net/wireless` stays cheap; the fallback `iw dev IFACE link` result,
including failure, is cached for ten seconds and invalidated when the interface changes.
Playback-position sampling waits on a generation-counted condition variable while
paused or without players; properties/name changes wake it, and only active playback
uses a one-second deadline. A signal racing with sampling cannot be lost.
Keyboard (XKB), display (RandR), clipboard (XFixes), tray (D-Bus), gestures (XI2),
and i3 (IPC subscription) block on events in normal operation; retry sleeps only
apply after a connection failure. The UI blink has no deadline without a focused input;
clock content arrives on sys samples, and OSD timers are armed only while visible.
ROG PropertiesChanged remains owned by the concurrent ROG service work.
Notification history writes for popup-only changes remain a separate optimization.

StatusNotifier tray (`services/tray.rs`, zbus, no XEmbed):

- `tray`: `{items:[{id,service,path,title,status,icon:{name?,theme_path?,png_path?}}]}`.
  The service owns `org.kde.StatusNotifierWatcher` with DoNotQueue when free,
  exports `/StatusNotifierWatcher`, and registers the process-specific
  `org.kde.StatusNotifierHost-<pid>` name. If another watcher owns the name,
  it imports its registered items and follows registration/removal signals.
  Items retain their bus service + object path as identity; a unique owner is
  tracked internally to remove them on NameOwnerChanged. GetAll reads the SNI
  properties, and SNI/PropertiesChanged signals refresh them without polling.
  Passive items stay in the topic but produce no bar widget. NeedsAttention
  selects the attention icon, falling back to the normal icon. ToolTip is read
  as a fallback title; the bar tooltip is the plain title.
- IconPixmap/AttentionIconPixmap are network-order ARGB32, converted to straight
  RGBA PNGs in `$XDG_CACHE_HOME/bar-daemon/tray` (or `~/.cache/bar-daemon/tray`).
  Content-addressed paths let the existing image cache detect each new icon.
  Named icons use the engine's existing freedesktop icon lookup, including
  absolute paths; IconThemePath supplies app-private icon files.
- `tray_menu`: `{key,title,root,seq}`, an internal popup request. `key` is the
  service concatenated with its object path. `root` recursively contains
  `{id,label,separator,enabled,visible,toggle,checked,submenu,children}`. Dbusmenu
  calls AboutToShow before GetLayout and Event(id,"clicked",variant(0),0) for
  actions. Submenu pages have a Back action. A transparent managed popup canvas uses
  outside clicks, focus-out and Escape to dismiss the menu. Its colors,
  border, radius and shadow come from `theme::floating_widget`.
- Left click calls Activate with physical X11 root-pointer coordinates; an
  ItemIsMenu or an Activate error requests the menu. Middle calls
  SecondaryActivate; right requests the menu; wheel calls Scroll(±120,"vertical").
  A client without a usable dbusmenu falls back to its ContextMenu method.
  Remote calls run on service/command threads, never on the UI thread.

Validation: `cargo test --test tray_bus` starts a private dbus-daemon and a
fake SNI/dbusmenu peer, checking registration, pixels, menu flags, submenu,
click/secondary/scroll calls, Passive/attention signals and disconnection.
`cargo run --example tray -- --item` exposes that peer on the current session
until Ctrl-C; `--host` runs only the tray service (no bar, socket or i3 gaps).
`XDG_CACHE_HOME=$PWD/target/tray/cache dbus-run-session -- cargo run --example
tray -- --shots` exercises the service and writes `target/tray/bar-tray.png`,
`bar-tray-vertical.png`, `tray-menu.png` and `topic.json` offscreen. The same
`--shots` works on the real session without starting a second bar.

Visual source: `origin/pre-astal:ags/widget/bar/buttons/SysTray.ts` (individual
PanelButton icons with hover and tooltip) and Aylur's right-side system group.
The i3 eww port omitted systemtray; the Rust tray sits before the system/power
buttons in that group and inserts no element or spacing when empty.

ROG Control Center (`services/rog.rs`, `views/rog.rs`, system-bus zbus):

- `rog`: `{available:false}` without asusd. Otherwise
  `{available:true,model,profile,profile_name,profiles:[{id,name}],on_ac,on_battery,
  auto_ac,auto_battery,charge_limit,ppt_enabled,keyboard,attrs,fans,error}`.
  Optional property reads become null, never fabricated zeroes. `keyboard` is null
  or `{path,brightness,levels:[u32],static_colour,colour:[r,g,b]?}`;
  `attrs[name]` is `{value:i32?,min:i32?,max:i32?,possible:[i32],step:i32,
  writable:bool,hint:string}`. `fans` is null or
  `[{name,pwm:[u8;8],temp:[u8;8],enabled,chart_path:string?}]` for the active
  profile. Firmware returns PWM first, then temperatures. PWM uses 0–255;
  charts show it against 0–110°C and rasterize SVG directly at the display scale.
  Battery telemetry stays in `sys.battery` and is reused by the dialog.
- IDs are mapped explicitly: 0 Balanced/Equilibrado, 1 Performance/Rendimiento,
  2 Quiet/Silencioso, 3 LowPower/Bajo consumo, 4 Custom/Personalizado. Preserve
  the daemon's choice order (GA605KP: 2,0,1; busctl prefixes the array with
  its length 3). Checked against local
  `asusctl profile list/get` and upstream's
  [PlatformProfile enum](https://github.com/OpenGamingCollective/asusctl/blob/main/rog-platform/src/platform.rs).
- The service subscribes before the initial snapshot and refreshes on
  PropertiesChanged beneath `/xyz/ljones` and asusd NameOwnerChanged, including
  daemon disappearance/reappearance. No polling timer. All calls and disk caches
  stay off the UI thread; reads/writes are serialized and proxies disable property
  caches. The view requests a fresh snapshot on opening.
- Backend IPC: `rog profile <id>`, `rog on-ac <id>`, `rog on-battery <id>`,
  `rog charge-limit <20..100, step 5>`, `rog full-charge`, `rog brightness <0..3>`,
  `rog colour <r> <g> <b>`, `rog attr <name> <integer>`, `rog fans <true|false>`.
  Uses Properties.Set or asusd methods only, with fresh supported values/ranges
  checked before writes. Firmware errors appear in `error` and in the dialog.
  `gpu_mux_mode`, `dgpu_disable`, and informational `nv_base_tgp` are blocked
  by the backend as well as the view; MUX/dGPU require reboot. Controls with no
  readable current value or usable bounds are disabled. PPT group enablement
  is displayed; the panel does not enable it implicitly. Fan enable/disable is
  supported; editing individual curve points is deferred. AC/battery selectors
  set the stored target profiles and honor asusd's existing auto-switch flags.
- `toggle rog` opens a focused managed dialog, with Escape, focus-out, close
  button and transparent-background clicks dismissing it. The existing laptop
  M4 (`XF86Launch1`) binding already invokes this command.

Validation: `cargo test --test rog_bus` launches an isolated dbus-daemon as a
fake system bus and checks absent/restarting asusd, profile mapping, failed
firmware reads, Aura structure parsing, external PropertiesChanged, writes and
read-only/range guards. No hardware is touched by tests.
`cargo run --release --example rog -- --shots` writes `target/rog/rog-panel.png`
(1x), `rog-panel-1.6x.png`, disabled/unavailable variants and `fixture.json`.
`--dump` prints a fresh read-only real topic; `--brightness-test` explicitly
checks medium→low→medium with readback and unconditional restoration after the
first call (requires initial brightness 2). `--watch` runs only the ROG service.
