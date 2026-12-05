#!/usr/bin/env bash
# Screenshot (full screen or region), stamp the watermark and copy it to the
# clipboard. X11 port of the Hyprland script (grim/slurp/wl-copy → maim/xclip).
#
#   take_edit_copy.sh full|region
#
# SCREENSHOT_GEOM=WxH+X+Y skips the interactive selection in region mode.
set -euo pipefail

MODE="${1:-region}"
OUTPUT_DIR="$HOME/Pictures/Screenshots"
STAMP="$(date +%Y-%m-%d_%H-%M-%S)"
FILE="$OUTPUT_DIR/Screenshot_${STAMP}.png"
EDITED="$OUTPUT_DIR/Screenshot_${STAMP}_edited.png"

require_command() {
    if ! command -v "$1" >/dev/null 2>&1; then
        notify-send "Screenshot" "Missing dependency: $1" 2>/dev/null || true
        echo "take_edit_copy: missing dependency: $1" >&2
        exit 1
    fi
}

capture_full() {
    maim -u "$FILE"
}

capture_region() {
    if [ -n "${SCREENSHOT_GEOM:-}" ]; then
        maim -u -g "$SCREENSHOT_GEOM" "$FILE"
        return
    fi
    # Escape/right click cancels the selection: maim exits non-zero, no file.
    if ! maim -s -u "$FILE" 2>/dev/null; then
        rm -f "$FILE"
        exit 0
    fi
}

# Watermark: Nerd Font icon + name on a rounded, translucent dark pill,
# centred at the bottom. WATERMARK_TEXT overrides the name.
WATERMARK_TEXT="${WATERMARK_TEXT:-Nosfeik}"
WATERMARK_ICON=$'\uf446'

post_process() {
    if ! command -v magick >/dev/null 2>&1; then
        cp "$FILE" "$EDITED"
        return
    fi
    local label="$OUTPUT_DIR/.wm_${STAMP}.png"
    # Text with padding, then a rounded-rectangle alpha mask over it.
    magick -background '#171717' -fill '#6791c9' -font "Hack-Nerd-Font-Regular" -pointsize 30 \
        label:" ${WATERMARK_ICON}  ${WATERMARK_TEXT} " -bordercolor '#171717' -border 16x8 \
        \( +clone -alpha extract -fill black -colorize 100 -fill white \
           -draw "roundrectangle 0,0 %[fx:w-1],%[fx:h-1] 16,16" \) \
        -alpha off -compose CopyOpacity -composite \
        -channel A -evaluate multiply 0.85 +channel "$label"
    magick "$FILE" "$label" -gravity South -geometry +0+18 -compose over -composite "$EDITED"
    rm -f "$label"
}

require_command maim
require_command xclip
require_command notify-send
mkdir -p "$OUTPUT_DIR"

case "$MODE" in
    full) capture_full ;;
    region) capture_region ;;
    *)
        echo "usage: $(basename "$0") full|region" >&2
        exit 2
        ;;
esac

# Nothing captured (empty selection): leave quietly.
if [ ! -s "$FILE" ]; then
    rm -f "$FILE"
    exit 0
fi

post_process
xclip -selection clipboard -t image/png -i "$EDITED"
notify-send "Screenshot saved" "$(basename "$EDITED") copied to clipboard"
