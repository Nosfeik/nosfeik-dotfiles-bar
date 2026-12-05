#!/bin/sh
# References were captured before editing under target/reference-*.
# Legacy examples ignore SCALE; shots_scaled exercises the explicit scale API.
set -eu
cd "$(dirname "$0")/.."
item=${1:-verify}
limit=${2:-1} # only shadows may differ by one channel level
profile=${AYLUR_PIXEL_PROFILE:-debug}
a=target/check-$item
mkdir -p "$a"
if [ "$profile" = release ]; then
    cargo build --release --examples > "$a/build.log" 2>&1
else
    cargo --config 'profile.dev.package.aylur-shell.opt-level=3' --config 'profile.dev.package.tiny-skia.opt-level=3' --config 'profile.dev.package.image.opt-level=3' build --examples > "$a/build.log" 2>&1
fi
for ex in shots views_bar views_tools views_popups; do
    AYLUR_SHELL_SCALE=1.0 target/"$profile"/examples/"$ex" > "$a/$ex.log" 2>&1
done
python tools/compare_png.py target/reference-1.0 target/shots "$limit"
python tools/compare_png.py target/reference-1.6 target/shots "$limit"
AYLUR_SHELL_SCALE=1.6 target/"$profile"/examples/shots_scaled
python tools/compare_png.py target/reference-scaled target/shots/scaled "$limit"
