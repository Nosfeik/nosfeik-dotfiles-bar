#!/usr/bin/env bash
# Environment/argv integration checks; no X server, packages or real IM needed.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/mock" "$tmp/config/i3-local"
ln -s "$repo/profiles/vm/bin" "$tmp/config/i3-local/bin"
ln -s "$repo/profiles/common/bin/session-exec" "$tmp/config/i3-local/session-exec"
cat >"$tmp/mock/systemd-detect-virt" <<'EOF'
#!/bin/sh
printf '%s\n' "$TEST_VIRT"
[ "$TEST_VIRT" != none ]
EOF
cat >"$tmp/mock/pgrep" <<'EOF'
#!/bin/sh
# Require a user-scoped exact process-name check.
[ "$1" = -u ] && [ "$2" = "$(id -u)" ] && [ "$3" = -x ] || exit 2
case "$TEST_IM" in
    absent) exit 1 ;;
    *) printf '%s\n' "$TEST_IM" | /usr/bin/grep -Ex "$4" >/dev/null ;;
esac
EOF
cat >"$tmp/mock/probe" <<'EOF'
#!/bin/sh
printf '%s|%s|%s\n' "${GTK_IM_MODULE-unset}" "${LIBGL_ALWAYS_SOFTWARE-unset}" "$(command -v kitty)"
printf '<%s>\n' "$@"
EOF
printf '#!/bin/sh\nexit 99\n' >"$tmp/mock/kitty"
chmod +x "$tmp/mock/"*
export XDG_CONFIG_HOME="$tmp/config" PATH="$tmp/mock:/usr/bin:/bin"
export TEST_VIRT=oracle TEST_IM=absent GTK_IM_MODULE=ibus
unset LIBGL_ALWAYS_SOFTWARE
runner="$repo/profiles/common/bin/session-exec"
result=$("$runner" probe 'argument with spaces' --hold)
[[ "$result" == "simple|unset|$tmp/config/i3-local/bin/kitty"$'\n<argument with spaces>\n<--hold>' ]]
for TEST_IM in ibus-daemon fcitx5 uim-xim; do
    export TEST_IM
    [[ $("$runner" probe) == "ibus|unset|$tmp/config/i3-local/bin/kitty"$'\n<>' ]]
done
export TEST_IM=absent
export TEST_VIRT=vmware
[[ $("$runner" probe) == "simple|unset|$tmp/mock/kitty"$'\n<>' ]]
export TEST_VIRT=none
[[ $("$runner" probe) == "ibus|unset|$tmp/mock/kitty"$'\n<>' ]]
export TEST_VIRT=oracle
unset GTK_IM_MODULE
[[ $("$runner" probe) == "simple|unset|$tmp/config/i3-local/bin/kitty"$'\n<>' ]]
# Laptop has no session-env and must preserve the caller's environment.
rm "$tmp/config/i3-local/bin"
ln -s "$repo/profiles/laptop/bin" "$tmp/config/i3-local/bin"
[[ $("$runner" probe) == "unset|unset|$tmp/mock/kitty"$'\n<>' ]]

# Intercept the final exec boundary rather than starting graphical kitty.
rm "$tmp/config/i3-local/session-exec"
cp "$tmp/mock/probe" "$tmp/config/i3-local/session-exec"
for TEST_VIRT in oracle vmware none; do
    export TEST_VIRT
    expected='unset'
    [ "$TEST_VIRT" != oracle ] || expected=1
    result=$("$repo/profiles/vm/bin/kitty" --title 'two words' +open 'file:///a b')
    [[ "$result" == "unset|$expected|$tmp/mock/kitty"$'\n</usr/bin/kitty>\n<--title>\n<two words>\n<+open>\n<file:///a b>' ]]
done
printf 'VM graphics environment and argv checks passed\n'
