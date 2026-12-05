#!/bin/sh
# CPU microbenchmarks plus Expose replay under a private Xvfb server.
set -eu
cd "$(dirname "$0")/.."
AYLUR_SHELL_SCALE=1.0
export AYLUR_SHELL_SCALE
unset AYLUR_NO_SHM
mkdir -p target/perf
rm -f target/perf/display
 # GLX is unused; keep the host GPU EGL driver out of the isolated server.
LIBGL_ALWAYS_SOFTWARE=1 __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json Xvfb -extension GLX -displayfd 3 -screen 0 1600x1000x24 -nolisten tcp 3>target/perf/display >target/perf/xvfb.log 2>&1 &
xserver_pid=$!
trap 'kill "$xserver_pid" 2>/dev/null || true' EXIT HUP INT TERM
attempt=0
while [ ! -s target/perf/display ]; do
    kill -0 "$xserver_pid"
    attempt=$((attempt + 1))
    [ "$attempt" -lt 100 ]
    sleep 0.05
done
DISPLAY=":$(cat target/perf/display)"
export DISPLAY
cargo test --release --lib bench_ -- --ignored --nocapture --test-threads=1
cargo test --lib expose_replays_pixels_without_invalidating_paint -- --ignored --test-threads=1
AYLUR_NO_SHM=1 cargo test --lib expose_replays_pixels_without_invalidating_paint -- --ignored --test-threads=1
