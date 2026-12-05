#!/bin/sh
# Never connect to the user's X server. Test both upload paths in a private Xvfb.
set -eu
cd "$(dirname "$0")/.."
run_dir=$(mktemp -d)
trap 'kill "$xserver_pid" 2>/dev/null || true; rm -rf "$run_dir"' EXIT HUP INT TERM
Xvfb -extension GLX -displayfd 3 -screen 0 1600x1000x24 -nolisten tcp 3>"$run_dir/display" >"$run_dir/xvfb.log" 2>&1 &
xserver_pid=$!
tries=0
while [ ! -s "$run_dir/display" ]; do
    kill -0 "$xserver_pid"
    tries=$((tries + 1))
    [ "$tries" -lt 100 ]
    sleep 0.05
done
DISPLAY=":$(cat "$run_dir/display")"
export DISPLAY
for scale in 1 1.6; do
    for plain in 0 1; do
        unset AYLUR_NO_SHM
        if [ "$plain" = 1 ]; then export AYLUR_NO_SHM=1; fi
        AYLUR_SHELL_SCALE=$scale cargo test -j6 --lib popup_reuse -- --ignored --test-threads=1
    done
done
for name in expose_replays_pixels_without_invalidating_paint input_burst_keeps_every_edit_before_a_paint; do
    cargo test -j6 --lib "$name" -- --ignored --test-threads=1
done
