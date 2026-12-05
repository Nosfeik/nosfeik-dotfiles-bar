#!/usr/bin/env bash
# Exercise installer functions without installing packages or touching the host.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/home"
mkdir -p "$HOME" "$tmp/mock"
export PATH="$tmp/mock:$PATH"
# shellcheck disable=SC1090 # load only the named function, never run the installer
load_function() { source <(sed -n "/^$1() {$/,/^}$/p" "$repo/install.sh"); }
load_function default_file_manager
load_function check_display_manager
load_function setup_vm_kitty_desktops
info() { :; }
warn() { printf '%s\n' "$*" >>"$tmp/warnings"; }
have() { return 0; }
run() { "$@"; }
write_file() { mkdir -p "$(dirname "$1")"; printf '%s\n' "$2" >"$1"; }
ensure_i3_session() { :; }
systemctl() { return 0; }
backup() { mv "$1" "$1.original"; }
xdg-mime() {
    if [ "$1" = query ]; then printf '%s\n' "$TEST_DEFAULT"; else printf '%s\n' "$*" >>"$tmp/mime"; fi
}
for TEST_DEFAULT in '' kitty-open.desktop kitty.desktop org.gnome.Terminal.desktop org.kde.konsole.desktop xdg-open.desktop; do
    rm -f "$tmp/mime"
    default_file_manager
    grep -qx 'default org.gnome.Nautilus.desktop inode/directory application/x-gnome-saved-search' "$tmp/mime"
done
for TEST_DEFAULT in org.gnome.Nautilus.desktop thunar.desktop org.kde.dolphin.desktop pcmanfm.desktop caja.desktop nemo.desktop custom-files.desktop; do
    rm -f "$tmp/mime"
    default_file_manager
    [ ! -e "$tmp/mime" ]
done
# The written startx client reads .xprofile exactly once before starting i3.
printf '# sesión personal\n' >"$HOME/.xinitrc"
check_display_manager
[ "$(cat "$HOME/.xinitrc.original")" = '# sesión personal' ]
check_display_manager
sh -n "$HOME/.xinitrc"
shellcheck "$HOME/.xinitrc"
# shellcheck disable=SC2016 # evaluated by the generated xprofile
printf 'export KITTY_CONFIG_DIRECTORY="$HOME/.config/i3-local/kitty"\nprintf "sourced\\n" >>"$HOME/sources"\n' >"$HOME/.xprofile"
cat >"$tmp/mock/i3" <<'SH'
#!/bin/sh
printf '%s\n' "$KITTY_CONFIG_DIRECTORY"
SH
# Keep host xinit hooks from contacting the actual user bus.
for command in systemctl dbus-update-activation-environment; do
    printf '#!/bin/sh\nexit 0\n' >"$tmp/mock/$command"
    chmod +x "$tmp/mock/$command"
done
chmod +x "$tmp/mock/i3"
result=$(sh "$HOME/.xinitrc")
[ "$result" = "$HOME/.config/i3-local/kitty" ]
[ "$(cat "$HOME/sources")" = sourced ]

# Replace only the vendor fixture directory in this function; both desktops
# are absent, so only the required kitty.desktop should produce a warning.
# shellcheck disable=SC1090 # same function, with an isolated vendor fixture
source <(sed -n '/^setup_vm_kitty_desktops() {$/,/^}$/p' "$repo/install.sh" |
    sed "s|/usr/share/applications/|$tmp/vendor/|g")
export PROFILE=vm VIRT=oracle CONFIG_DIR="$HOME/.config"
: >"$tmp/warnings"
setup_vm_kitty_desktops
[ "$(wc -l <"$tmp/warnings")" -eq 1 ]
grep -q '/kitty.desktop;' "$tmp/warnings"
if grep -q 'kitty-open.desktop' "$tmp/warnings"; then exit 1; fi
printf 'Installer file manager, startx environment and optional desktop checks passed\n'
