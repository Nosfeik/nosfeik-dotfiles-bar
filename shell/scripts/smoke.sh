#!/usr/bin/env bash
# Live smoke test of aylur-shell inside a nested X server. Never touches the
# user's session: own Xvfb display, own D-Bus session (dbus-run-session), a
# throwaway i3, and temp XDG_RUNTIME_DIR/CACHE/CONFIG so the IPC socket, the
# i3 socket, caches, wallpaper links and the theme hook all live in a temp dir.
# PulseAudio is pointed at a socket that does not exist and brightnessctl is a
# shim, so `volume`/`brightness` never change the real machine.
#
#   shell/scripts/smoke.sh            # builds --release first
#   SMOKE_NO_BUILD=1 shell/scripts/smoke.sh
#
# Screenshots: shell/target/smoke/*.png. Exit status is non-zero on any failure.
set -euo pipefail

SHELL_DIR=$(cd "$(dirname "$0")/.." && pwd)
SCRIPT=$SHELL_DIR/scripts/smoke.sh
DISPLAY_NUM=${SMOKE_DISPLAY:-97}

if [[ -z ${AYLUR_SMOKE_INNER:-} ]]; then
    missing=()
    for tool in Xvfb i3 dbus-run-session notify-send import xdotool jq; do
        command -v "$tool" >/dev/null || missing+=("$tool")
    done
    if ((${#missing[@]})); then
        echo "smoke: missing tools: ${missing[*]}" >&2
        exit 2
    fi
    # :97 unless taken (another nested X); then the next free one up to :106.
    first=$DISPLAY_NUM
    while [[ -e /tmp/.X11-unix/X$DISPLAY_NUM || -e /tmp/.X$DISPLAY_NUM-lock ]]; do
        if ((++DISPLAY_NUM > first + 9)); then
            echo "smoke: displays :$first..:$((first + 9)) are all in use" >&2
            exit 2
        fi
    done
    ((DISPLAY_NUM == first)) || echo "smoke: :$first is in use, using :$DISPLAY_NUM"
    export SMOKE_DISPLAY=$DISPLAY_NUM
    if [[ -z ${SMOKE_NO_BUILD:-} ]]; then
        (cd "$SHELL_DIR" && cargo build --release --quiet)
    fi
    # Nothing of the user's session leaks in: a fresh bus, no i3/pulse sockets.
    exec env -u DBUS_SESSION_BUS_ADDRESS -u I3SOCK -u SWAYSOCK -u WAYLAND_DISPLAY \
        AYLUR_SMOKE_INNER=1 dbus-run-session -- "$SCRIPT" "$@"
fi

BIN=$SHELL_DIR/target/release/aylur-shell
OUT=$SHELL_DIR/target/smoke
[[ -x $BIN ]] || { echo "smoke: $BIN not built" >&2; exit 2; }
mkdir -p "$OUT"
rm -f "$OUT"/*.png

TMP=$(mktemp -d /tmp/aylur-smoke.XXXXXX)
export XDG_RUNTIME_DIR=$TMP/run XDG_CACHE_HOME=$TMP/cache XDG_CONFIG_HOME=$TMP/config
mkdir -p "$XDG_RUNTIME_DIR" "$XDG_CACHE_HOME" "$XDG_CONFIG_HOME" "$TMP/bin"
chmod 700 "$XDG_RUNTIME_DIR"
export DISPLAY=:$DISPLAY_NUM
export PULSE_SERVER=unix:$TMP/no-pulse
export AYLUR_SHELL_ASSETS=$TMP/assets
cp -r "$SHELL_DIR/../eww/assets" "$AYLUR_SHELL_ASSETS"

# brightnessctl shim: logs its arguments, answers `-m` like the real one.
cat >"$TMP/bin/brightnessctl" <<EOF
#!/bin/sh
echo "\$*" >>"$TMP/brightnessctl.log"
case "\$*" in *-m*) echo "fake,backlight,50,50%,100" ;; esac
EOF
chmod +x "$TMP/bin/brightnessctl"
export PATH=$TMP/bin:$PATH

PIDS=()
cleanup() {
    for ((i = ${#PIDS[@]} - 1; i >= 0; i--)); do
        kill "${PIDS[i]}" 2>/dev/null || true
    done
    wait 2>/dev/null || true
    rm -rf "$TMP"
}
trap cleanup EXIT

FAILED=0
ok() { echo "ok   $*"; }
fail() { echo "FAIL $*"; FAILED=1; }
wait_for() { # seconds, command...
    local deadline=$((SECONDS + $1)); shift
    until "$@" >/dev/null 2>&1; do
        ((SECONDS < deadline)) || return 1
        sleep 0.2
    done
}
shot() {
    if import -display "$DISPLAY" -window root "$OUT/$1.png"; then
        ok "screenshot $OUT/$1.png"
    else
        fail "screenshot $1"
    fi
}
visible() { xdotool search --onlyvisible --name "^$1\$"; }
ashell() { "$BIN" "$@"; }

Xvfb "$DISPLAY" -screen 0 1600x1000x24 -nolisten tcp >"$TMP/xvfb.log" 2>&1 &
PIDS+=($!)
wait_for 10 xdotool getdisplaygeometry || { fail "Xvfb did not start"; exit 1; }
ok "Xvfb $DISPLAY"

cat >"$TMP/i3.conf" <<'EOF'
# i3 config file (v4)
font pango:monospace 8
default_border none
EOF
i3 -c "$TMP/i3.conf" >"$TMP/i3.log" 2>&1 &
PIDS+=($!)
wait_for 10 i3 --get-socketpath || { fail "i3 did not start"; exit 1; }
I3SOCK=$(i3 --get-socketpath)
case $I3SOCK in "$TMP"/*) ;; *) fail "i3 socket outside the temp dir: $I3SOCK"; exit 1 ;; esac
export I3SOCK
ok "i3 ($I3SOCK)"

# USER is only for i3.rs's /tmp/i3-$USER fallback scan; I3SOCK already wins.
USER=aylur-smoke "$BIN" >"$TMP/shell.log" 2>&1 &
PIDS+=($!)
SOCK=$XDG_RUNTIME_DIR/aylur-shell.sock
if ! wait_for 15 test -S "$SOCK"; then
    fail "aylur-shell did not create $SOCK"; cat "$TMP/shell.log"; exit 1
fi
ok "aylur-shell running, socket $SOCK"
# The daemon starts with no bar; i3's autostart opens it the same way.
ashell bar left || fail "bar left"
if ! wait_for 15 visible bar_left; then
    fail "no bar window mapped"
    for w in $(xdotool search --class aylur-shell 2>/dev/null); do
        echo "  window $w: $(xdotool getwindowname "$w" 2>/dev/null)"
    done
    cat "$TMP/shell.log"; exit 1
fi
wait_for 10 ashell dump notifications || fail "notifications topic never published"
shot 01-bar

# Notification with actions: notify-send waits for the action and prints its key.
notify-send -a "Smoke" -t 60000 -A ok=Aceptar -A no=Rechazar \
    "Prueba de humo" "Notificación con dos acciones" >"$TMP/notify.out" 2>&1 &
NOTIFY=$!
PIDS+=($NOTIFY)
if wait_for 10 sh -c "'$BIN' dump notifications | jq -e '.popups | length == 1'"; then
    ok "notification popup listed"
else
    fail "notification never reached popups"
fi
dump=$(ashell dump notifications)
id=$(jq -r '.notifications[-1].id' <<<"$dump")
[[ $(jq -r '.notifications[-1].actions | map(.id) | join(",")' <<<"$dump") == ok,no ]] &&
    ok "actions ok,no" || fail "actions: $dump"
wait_for 5 visible notifications_popup && ok "notifications_popup window mapped" ||
    fail "notifications_popup window not visible"
sleep 0.5
shot 02-notification
if ashell notify action "$id" 0 && wait_for 5 sh -c "! kill -0 $NOTIFY" &&
    grep -qx ok "$TMP/notify.out"; then
    ok "action invoked, notify-send got 'ok'"
else
    fail "action round trip: $(cat "$TMP/notify.out")"
fi
[[ $(ashell dump notifications | jq '.count') == 0 ]] && ok "notification closed" ||
    fail "notification still listed"

if ashell toggle quicksettings && wait_for 5 visible quicksettings; then
    ok "quicksettings open"
    sleep 0.5
    shot 03-quicksettings
    ashell close quicksettings && wait_for 5 sh -c "! xdotool search --onlyvisible --name '^quicksettings\$'" &&
        ok "quicksettings closed" || fail "quicksettings did not close"
else
    fail "toggle quicksettings"
fi

ashell volume set 30 && ok "volume set 30" || fail "volume set 30 exit $?"
ashell volume bogus 2>/dev/null && fail "volume bogus accepted" || ok "volume bogus rejected"
if compgen -G '/sys/class/backlight/*' >/dev/null; then
    ashell brightness up && grep -q 'set 5%+' "$TMP/brightnessctl.log" &&
        ok "brightness up (shim: $(head -1 "$TMP/brightnessctl.log"))" || fail "brightness up"
else
    # No backlight here: the command must fail cleanly without calling brightnessctl.
    err=$(ashell brightness up 2>&1) && fail "brightness up without a backlight succeeded" ||
        { [[ $err == *"no backlight device"* && ! -e $TMP/brightnessctl.log ]] &&
            ok "brightness up: no backlight device (expected here)" || fail "brightness up: $err"; }
fi

ashell close-all && ok "close-all" || fail "close-all"
if ! kill -0 "${PIDS[2]}" 2>/dev/null; then
    fail "aylur-shell died"; cat "$TMP/shell.log"
fi
echo "rss: $(ps -o rss= -p "${PIDS[2]}") KiB"

if ((FAILED)); then
    echo "--- aylur-shell log"; cat "$TMP/shell.log"
    echo "smoke: FAILED"; exit 1
fi
echo "smoke: all ok"
