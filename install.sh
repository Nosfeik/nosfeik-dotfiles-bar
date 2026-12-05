#!/usr/bin/env bash
# Installer for the i3 port of Aylur's bar (aylur-shell) on X11.
#
#   ./install.sh [--vm | --laptop] [--kali | --arch] [options]
#
# Profile (profiles/<name>, see profiles/README.md). Asked interactively when
# omitted and stdin is a terminal:
#   --vm            Kali in VirtualBox/VMware: Aylur's binds, no compositor
#   --laptop        ROG Zephyrus G16 (AMD iGPU + NVIDIA dGPU): Hyprland binds
# Distro (autodetected from /etc/os-release when omitted):
#   --kali          apt; builds ly as login manager (works from a Kali without a desktop)
#   --arch          pacman; keeps the display manager that is already enabled
# Options:
#   --no-packages   skip apt/pacman (packages already installed); --no-apt is an alias
#   --no-ly         Kali: keep the current login manager instead of ly
#   --no-fonts      skip the Nerd Fonts and Phosphor
#   --no-themes     skip the GTK theme and icons (adw-gtk3, kora-pgrey)
#   --no-terminal   skip zsh, powerlevel10k, lsd and bat
#   --no-nautilus   keep the current file manager
#   --no-gpu-guard  laptop: skip gpu-primary-guard
#   -y, --yes       no menus; in a VM defaults to --vm; installs everything not turned off
#   --plain         plain line-by-line output instead of the checklist with progress
#   --dry-run       print every action without doing anything
#   -h, --help      this help
#
# Without a profile flag, in a terminal, it shows a menu to pick the profile
# and a checklist of components. The output of each step goes to
# ~/.local/state/nosfeik-dotfiles-bar/install.log.
#
# Idempotent: run it again after `git pull` to rebuild and relink. Run it as
# your normal user; sudo is used for packages, /usr/local/bin and /etc.

set -Eeuo pipefail

NERD_FONTS_VERSION="v3.5.1"
# ly is not packaged in Kali/Debian: it is built with Zig. v1.3.2 is the
# newest release whose dependencies all live on GitHub; Zig comes from the
# official builds published on PyPI (package "ziglang").
LY_VERSION="v1.3.2"
ZIG_VERSION="0.15.1"
LY_TTY="2"
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SRC_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/aylur-i3/src"
FONT_DIR="$HOME/.local/share/fonts"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}"
BIN_DIR="/usr/local/bin"
STAMP="$(date +%Y%m%d-%H%M%S)-$$"
BACKUP_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/nosfeik-dotfiles-bar-backup-$STAMP"

PROFILE=""
DISTRO=""
DO_PACKAGES=1
DO_LY=1
DO_FONTS=1
DO_THEMES=1
DO_TERMINAL=1
DO_NAUTILUS=1
DO_GPU_GUARD=1
ASSUME_YES=0
PLAIN=0
DRY_RUN=0
LOG_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/nosfeik-dotfiles-bar"
LOG="$LOG_DIR/install-$STAMP.log"

if [ -t 1 ]; then
    C_RED=$'\033[1;31m' C_BLUE=$'\033[1;34m' C_YELLOW=$'\033[1;33m' C_DIM=$'\033[2m' C_OFF=$'\033[0m'
else
    C_RED="" C_BLUE="" C_YELLOW="" C_DIM="" C_OFF=""
fi
usage() { sed -n '2,/^$/{s/^# \{0,1\}//;p}' "$0"; }
die() { printf '%sxx%s %s\n' "$C_RED" "$C_OFF" "$*" >&2; exit 1; }
info() { printf '%s==>%s %s\n' "$C_BLUE" "$C_OFF" "$*"; }
warn() { printf '%s!!%s %s\n' "$C_YELLOW" "$C_OFF" "$*" >&2; }
dry() { printf '%s[dry-run]%s ' "$C_DIM" "$C_OFF"; }

# Bounds apply in background steps too. 1 KiB/s tolerates a 3 Mbps link.
export CARGO_NET_RETRY=3 CARGO_HTTP_TIMEOUT=60 CARGO_HTTP_LOW_SPEED_LIMIT=1024
export GIT_TERMINAL_PROMPT=0
# setup_rust runs in a subshell: later steps also need the new cargo.
export PATH="$HOME/.cargo/bin:$PATH"
CURL_OPTS=(--connect-timeout 20 --max-time 1800 --speed-limit 1024 --speed-time 60
    --retry 3 --retry-delay 2 --retry-max-time 1800)
APT_OPTS=(-o Acquire::Retries=3 -o Acquire::http::Timeout=30
    -o Acquire::https::Timeout=30 -o Acquire::ftp::Timeout=30)
WORK_DIR=""
CURRENT_STEP="inicio"

fetch() { run curl "${CURL_OPTS[@]}" "$@"; }

# Only retry downloads/build tools; never interrupt a package transaction.
net_retry() {
    local attempt rc=1
    for attempt in 1 2 3; do
        if run timeout --kill-after=10s 30m "$@"; then return 0; else rc=$?; fi
        warn "Intento $attempt/3 falló ($rc): $*"
        [ "$DRY_RUN" -eq 1 ] || sleep 2
    done
    return "$rc"
}

clone_once() { # <url> <tag> <destination>; publish only a complete clone
    local url="$1" tag="$2" dst="$3" tmp
    [ -d "$dst/.git" ] && return 0
    if [ "$DRY_RUN" -eq 1 ]; then
        net_retry git -c http.lowSpeedLimit=1024 -c http.lowSpeedTime=60 clone \
            --depth 1 --branch "$tag" "$url" "$dst"
        return
    fi
    mkdir -p "$(dirname "$dst")"
    tmp=$(mktemp -d "$WORK_DIR/clone.XXXXXX")
    # Each retry needs a fresh destination after a failed clone.
    local attempt
    for attempt in 1 2 3; do
        rm -rf "$tmp/src"
        if timeout --kill-after=10s 30m git -c http.lowSpeedLimit=1024 -c http.lowSpeedTime=60 \
                clone --depth 1 --branch "$tag" "$url" "$tmp/src"; then
            publish_dir "$tmp/src" "$dst"
            return
        fi
        warn "No se pudo clonar $url (intento $attempt/3)"
    done
    return 1
}

# Keep errexit inside optional functions: testing the function with `if` or
# `||` would silently disable it throughout the function (and its children).
optional() {
    ( "$@" ) &
    local pid=$!
    if wait "$pid"; then return 0; fi
    warn "No se pudo completar $*: se omite. Log: $LOG"
}

set_once() { # <var> <value> <flag>
    local cur="${!1}"
    [ -z "$cur" ] || [ "$cur" = "$2" ] || die "$3 conflicts with --$cur"
    printf -v "$1" '%s' "$2"
}

for arg in "$@"; do
    case "$arg" in
        --vm) set_once PROFILE vm "$arg" ;;
        --laptop) set_once PROFILE laptop "$arg" ;;
        --kali) set_once DISTRO kali "$arg" ;;
        --arch) set_once DISTRO arch "$arg" ;;
        --no-packages|--no-apt) DO_PACKAGES=0 ;;
        --no-ly) DO_LY=0 ;;
        --no-fonts) DO_FONTS=0 ;;
        --no-themes) DO_THEMES=0 ;;
        --no-terminal) DO_TERMINAL=0 ;;
        --no-nautilus) DO_NAUTILUS=0 ;;
        --no-gpu-guard) DO_GPU_GUARD=0 ;;
        -y|--yes) ASSUME_YES=1 ;;
        --plain) PLAIN=1 ;;
        --dry-run) DRY_RUN=1 ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; die "unknown option: $arg" ;;
    esac
done

# ------------------------------------------------------------ helpers
# Every action that changes the system goes through one of these, so
# --dry-run prints exactly what a real run would do.
run() {
    if [ "$DRY_RUN" -eq 1 ]; then
        dry
        printf '%q ' "$@"
        printf '\n'
    else
        "$@"
    fi
}

# <path> <content> [sudo]: write a file only if its content changes.
write_file() {
    local path="$1" content="$2"
    if [ -f "$path" ] && [ "$(cat "$path")" = "$content" ]; then
        info "$path already up to date"
        return
    fi
    if [ "$DRY_RUN" -eq 1 ]; then
        dry
        printf 'write %s:\n' "$path"
        printf '%s\n' "$content" | sed 's/^/    | /'
        return
    fi
    # Preserve symlink targets (e.g. a user-managed .xprofile).
    [ ! -L "$path" ] || path=$(readlink -f "$path")
    local tmp mode=644
    tmp=$(mktemp "$WORK_DIR/config.XXXXXX")
    printf '%s\n' "$content" >"$tmp"
    [ ! -e "$path" ] || mode=$(stat -c %a "$path")
    atomic_install "$mode" "$tmp" "$path" "${3:-}"
    rm -f "$tmp"
    info "Wrote $path"
}

# Stage beside the destination so rename stays atomic across filesystems.
atomic_install() { # <mode> <source> <destination> [sudo]
    local mode="$1" src="$2" dst="$3" tmp sudo=()
    [ "${4:-}" != sudo ] || sudo=(sudo)
    if [ "$DRY_RUN" -eq 1 ]; then
        run "${sudo[@]}" install -m "$mode" "$src" "$dst (temporal + mv)"
        return
    fi
    "${sudo[@]}" mkdir -p "$(dirname "$dst")"
    tmp=$("${sudo[@]}" mktemp "$dst.tmp.XXXXXX")
    if "${sudo[@]}" install -m "$mode" "$src" "$tmp" && "${sudo[@]}" mv -fT "$tmp" "$dst"; then
        return
    fi
    "${sudo[@]}" rm -f "$tmp"
    return 1
}

publish_dir() { # <complete source directory> <destination> [sudo]
    local src="$1" dst="$2" tmp sudo=()
    [ "${3:-}" != sudo ] || sudo=(sudo)
    "${sudo[@]}" mkdir -p "$(dirname "$dst")"
    tmp=$("${sudo[@]}" mktemp -d "$dst.tmp.XXXXXX")
    if ! "${sudo[@]}" cp -RP "$src" "$tmp/new"; then
        "${sudo[@]}" rm -rf "$tmp"
        return 1
    fi
    if [ -e "$dst" ] || [ -L "$dst" ]; then
        "${sudo[@]}" mv -T "$dst" "$tmp/old"
    fi
    if ! "${sudo[@]}" mv -T "$tmp/new" "$dst"; then
        [ ! -e "$tmp/old" ] || "${sudo[@]}" mv -T "$tmp/old" "$dst"
        "${sudo[@]}" rm -rf "$tmp"
        return 1
    fi
    "${sudo[@]}" rm -rf "$tmp"
}

# Move <path> into $BACKUP_DIR, keeping its path relative to $HOME.
backup() {
    local path="$1" rel dest
    rel="${path#"$HOME"/}"
    dest="$BACKUP_DIR/$rel"
    info "Backing up $path -> $dest"
    [ -d "$(dirname "$dest")" ] || run mkdir -p "$(dirname "$dest")"
    run mv "$path" "$dest"
}

# Symlink <dst> -> <src>, backing up whatever was at <dst>.
link() {
    local src="$1" dst="$2"
    [ -e "$src" ] || die "missing in the repo: $src"
    if [ -L "$dst" ] && [ "$(readlink -f "$dst")" = "$(readlink -f "$src")" ]; then
        info "$dst already linked"
        return
    fi
    [ -d "$(dirname "$dst")" ] || run mkdir -p "$(dirname "$dst")"
    if [ "$DRY_RUN" -eq 1 ]; then
        if [ -e "$dst" ] || [ -L "$dst" ]; then backup "$dst"; fi
        run ln -s "$src" "$dst"
    else
        local tmp saved=""
        tmp=$(mktemp -d "$(dirname "$dst")/.link.XXXXXX")
        ln -s "$src" "$tmp/link"
        if [ -e "$dst" ] || [ -L "$dst" ]; then
            saved="$BACKUP_DIR/${dst#"$HOME"/}"
            backup "$dst"
        fi
        if ! mv -fT "$tmp/link" "$dst"; then
            [ -z "$saved" ] || mv -T "$saved" "$dst"
            rm -rf "$tmp"
            return 1
        fi
        rmdir "$tmp"
    fi
    info "Linked $dst -> $src"
}

# Make sure <dir> is a real directory (older installs symlinked whole dirs).
real_dir() {
    if [ -L "$1" ]; then
        backup "$1"
    fi
    [ -d "$1" ] || run mkdir -p "$1"
}

# Yes/no question; default answer when stdin is not a terminal or in --dry-run.
ask() { # <question> <default y|n>
    local reply
    if [ "$DRY_RUN" -eq 1 ] || [ ! -t 0 ]; then
        [ "$DRY_RUN" -eq 1 ] && info "(would ask: $1 — assuming '$2')"
        [ "$2" = y ]
        return
    fi
    read -r -p "$1 [$([ "$2" = y ] && echo Y/n || echo y/N)] " reply
    reply="${reply:-$2}"
    [[ "$reply" =~ ^[YySs] ]]
}

have() { command -v "$1" >/dev/null 2>&1; }

# ------------------------------------------------------------ interfaz
# Menú con flechas, checklist de componentes y lista de pasos con spinner y ✓
# (como lazy.nvim en NvChad). Solo con terminal: con --plain, --dry-run o la
# salida redirigida, todo sale línea por línea como siempre.
U_GREEN=$'\033[32m' U_RED=$'\033[31m' U_YELLOW=$'\033[33m' U_DIM=$'\033[2m' U_BOLD=$'\033[1m' U_OFF=$'\033[0m'
SPIN=(⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏)
UI=0
STEP_PID=""
SUDO_KEEP=""
KEY=""
MENU_CHOICE=0

term_cols() {
    local c
    c=$(stty size </dev/tty 2>/dev/null | cut -d' ' -f2)
    echo "${c:-80}"
}

read_key() { # deja en KEY: up | down | space | enter | quit | other
    local k="" k2=""
    IFS= read -rsn1 k </dev/tty || { KEY=quit; return; }
    if [ "$k" = $'\033' ]; then
        IFS= read -rsn2 -t 0.05 k2 </dev/tty || true
    fi
    case "$k$k2" in
        $'\033[A'|k|K) KEY=up ;;
        $'\033[B'|j|J) KEY=down ;;
        ' ') KEY=space ;;
        '') KEY=enter ;;
        q|Q|$'\033') KEY=quit ;;
        *) KEY=other ;;
    esac
}

ui_quit() {
    printf '\033[?25h\n'
    exit 1
}

# <título> <opción>...: deja el índice elegido en MENU_CHOICE.
menu_pick() {
    local title="$1"
    shift
    local opts=("$@") n=$# sel=0 i
    printf '\n  %s%s%s\n\n' "$U_BOLD" "$title" "$U_OFF"
    printf '\033[?25l'
    while :; do
        for i in "${!opts[@]}"; do
            if [ "$i" -eq "$sel" ]; then
                printf '\033[K  %s❯ %s%s\n' "$U_BOLD" "${opts[i]}" "$U_OFF"
            else
                printf '\033[K    %s%s%s\n' "$U_DIM" "${opts[i]}" "$U_OFF"
            fi
        done
        printf '\033[K\n\033[K  %s↑/↓ mover · enter elegir · q salir%s\n' "$U_DIM" "$U_OFF"
        read_key
        case "$KEY" in
            up) sel=$(((sel + n - 1) % n)) ;;
            down) sel=$(((sel + 1) % n)) ;;
            enter) break ;;
            quit) ui_quit ;;
        esac
        printf '\033[%dA' $((n + 2))
    done
    printf '\033[?25h'
    MENU_CHOICE=$sel
}

# <título> "VAR|Etiqueta|descripción"...: espacio cambia la variable DO_* (0/1).
checklist() {
    local title="$1"
    shift
    local items=("$@") n=$# sel=0 i var label desc mark
    printf '\n  %s%s%s\n\n' "$U_BOLD" "$title" "$U_OFF"
    printf '\033[?25l'
    while :; do
        for i in "${!items[@]}"; do
            IFS='|' read -r var label desc <<<"${items[i]}"
            if [ "${!var}" -eq 1 ]; then mark="${U_GREEN}[x]${U_OFF}"; else mark="${U_DIM}[ ]${U_OFF}"; fi
            if [ "$i" -eq "$sel" ]; then
                printf '\033[K  %s❯%s %s %s%s%s  %s%s%s\n' "$U_BOLD" "$U_OFF" "$mark" "$U_BOLD" "$label" "$U_OFF" "$U_DIM" "$desc" "$U_OFF"
            else
                printf '\033[K    %s %s\n' "$mark" "$label"
            fi
        done
        printf '\033[K\n\033[K  %s↑/↓ mover · espacio marcar · enter instalar · q salir%s\n' "$U_DIM" "$U_OFF"
        read_key
        case "$KEY" in
            up) sel=$(((sel + n - 1) % n)) ;;
            down) sel=$(((sel + 1) % n)) ;;
            space)
                IFS='|' read -r var label desc <<<"${items[sel]}"
                printf -v "$var" '%s' $((1 - ${!var}))
                ;;
            enter) break ;;
            quit) ui_quit ;;
        esac
        printf '\033[%dA' $((n + 2))
    done
    printf '\033[?25h'
}

fmt_secs() {
    if [ "$1" -ge 60 ]; then printf '%dm %02ds' $(($1 / 60)) $(($1 % 60)); else printf '%ds' "$1"; fi
}

# Última línea con texto del log (sin colores ni \r de las barras de progreso).
last_log_line() {
    { tail -c 800 "$LOG" | tr '\r' '\n' | sed 's/\x1b\[[0-9;?]*[A-Za-z]//g' \
        | grep -a -v '^[[:space:]]*$' | tail -n 1 | sed 's/^[[:space:]]*//'; } 2>/dev/null || true
}

# <etiqueta> <comando> [args...]: con UI corre el paso en segundo plano con su
# salida al log, muestra spinner, tiempo y la última línea del log, y al final
# ✓ con sus avisos o ✗ con las últimas líneas del log.
step() {
    local label="$1"
    shift
    CURRENT_STEP="$label"
    if [ "$DRY_RUN" -eq 1 ]; then
        "$@"
        return
    fi
    if [ "$UI" -eq 0 ]; then
        printf '\n== %s ==\n' "$label" | tee -a "$LOG"
        ("$@") 2>&1 | tee -a "$LOG"
        return
    fi
    local start=$SECONDS from i=0 cols rc line room
    from=$(($(wc -l <"$LOG") + 1))
    printf '\n== %s ==\n' "$label" >>"$LOG"
    ("$@") >>"$LOG" 2>&1 </dev/null &
    STEP_PID=$!
    cols=$(term_cols)
    printf '\033[?25l'
    while kill -0 "$STEP_PID" 2>/dev/null; do
        line=$(last_log_line)
        room=$((cols - ${#label} - 18))
        if [ "$room" -gt 10 ]; then line="${line:0:room}"; else line=""; fi
        printf '\r\033[K  %s %s  %s%s  %s%s' "${SPIN[i % 10]}" "$label" "$U_DIM" \
            "$(fmt_secs $((SECONDS - start)))" "$line" "$U_OFF"
        i=$((i + 1))
        sleep 0.1
    done
    if wait "$STEP_PID"; then rc=0; else rc=$?; fi
    STEP_PID=""
    if [ "$rc" -eq 0 ]; then
        printf '\r\033[K  %s✓%s %s  %s%s%s\n' "$U_GREEN" "$U_OFF" "$label" "$U_DIM" \
            "$(fmt_secs $((SECONDS - start)))" "$U_OFF"
        tail -n +"$from" "$LOG" | sed -n 's/^!! //p' | while IFS= read -r line; do
            printf '    %s! %s%s\n' "$U_YELLOW" "$line" "$U_OFF"
        done
    else
        printf '\r\033[K  %s✗%s %s\n\n' "$U_RED" "$U_OFF" "$label"
        tail -n +"$from" "$LOG" | tail -n 20 | sed 's/^/    /'
        printf '\n  Log completo: %s\n' "$LOG"
        exit "$rc"
    fi
}

ui_cleanup() {
    if [ -n "$STEP_PID" ]; then kill "$STEP_PID" 2>/dev/null || true; fi
    if [ -n "$SUDO_KEEP" ]; then kill "$SUDO_KEEP" 2>/dev/null || true; fi
    if [ -n "$WORK_DIR" ]; then rm -rf "$WORK_DIR"; fi
    if [ "$UI" -eq 1 ]; then printf '\033[?25h'; fi
}
trap ui_cleanup EXIT
trap 'rc=$?; if [ "$BASH_SUBSHELL" -eq 0 ]; then warn "Falló el paso: $CURRENT_STEP (código $rc). Log: $LOG"; fi; exit "$rc"' ERR
trap 'printf "\n"; exit 130' INT

# ------------------------------------------------------------ profile and distro
if [ "$(id -u)" -eq 0 ] && [ "$DRY_RUN" -eq 0 ]; then
    die "Run this script as your normal user (it calls sudo when needed)."
fi

INTERACTIVE=0
WANT_UI=0
if [ -t 1 ] && [ "$PLAIN" -eq 0 ] && [ "$DRY_RUN" -eq 0 ]; then WANT_UI=1; fi
# --yes sin perfil: vm solo si de verdad es una VM; el perfil laptop es
# específico de la ROG y no se elige solo.
if [ -z "$PROFILE" ] && [ "$ASSUME_YES" -eq 1 ]; then
    case "$(systemd-detect-virt 2>/dev/null || true)" in
        ""|none) die "--yes sin perfil en un equipo físico: pasa --laptop (o --vm)" ;;
        *) PROFILE=vm; info "Sin perfil con --yes en una VM: usando vm" ;;
    esac
fi
if [ -z "$PROFILE" ]; then
    if [ -t 0 ] && [ -t 1 ]; then
        INTERACTIVE=1
        printf '\n  %snosfeik-dotfiles-bar%s\n' "$U_BOLD" "$U_OFF"
        menu_pick "¿Dónde lo instalas?" \
            "vm       Kali o Arch en VirtualBox o VMware" \
            "laptop   ROG Zephyrus G16 (AMD + NVIDIA)"
        case "$MENU_CHOICE" in
            0) PROFILE=vm ;;
            1) PROFILE=laptop ;;
        esac
    else
        usage >&2
        die "no profile given and stdin is not a terminal: pass --vm or --laptop"
    fi
fi

if [ -z "$DISTRO" ]; then
    # shellcheck source=/dev/null
    os_id="$(. /etc/os-release 2>/dev/null && echo "${ID:-} ${ID_LIKE:-}")"
    case " $os_id " in
        *" kali "*) DISTRO=kali ;;
        *" arch "*) DISTRO=arch ;;
        *) die "could not detect the distro (/etc/os-release: '$os_id'): pass --kali or --arch" ;;
    esac
    [ "$WANT_UI" -eq 1 ] || info "Detected distro: $DISTRO"
fi
if [ "$DISTRO" = arch ] && [ "$DO_LY" -eq 0 ]; then
    info "--no-ly has no effect on Arch (ly is never installed there)"
fi

if [ "$INTERACTIVE" -eq 1 ] && [ "$ASSUME_YES" -eq 0 ]; then
    items=(
        "DO_PACKAGES|Paquetes del sistema|$([ "$DISTRO" = kali ] && echo apt || echo 'pacman --needed, sin -Syu')"
        "DO_FONTS|Fuentes|Nerd Fonts y Phosphor (los íconos de la barra)"
        "DO_THEMES|Tema GTK e íconos|adw-gtk3 y kora-pgrey"
        "DO_TERMINAL|Terminal|zsh, powerlevel10k, lsd y bat"
        "DO_NAUTILUS|Nautilus|explorador de archivos por defecto"
    )
    [ "$DISTRO" = kali ] && items+=("DO_LY|ly|pantalla de login (se compila con Zig)")
    [ "$PROFILE" = laptop ] && items+=("DO_GPU_GUARD|gpu-primary-guard|Xorg en la GPU AMD al arrancar")
    checklist "¿Qué instalo? La barra, i3 y sus configs van siempre; picom solo en laptop." "${items[@]}"
fi

# A real run always has a log; dry-run must not create even state files.
if [ "$DRY_RUN" -eq 0 ]; then
    mkdir -p "$LOG_DIR"
    : >"$LOG"
    ln -sfnT "$LOG" "$LOG_DIR/install.log"
    WORK_DIR=$(mktemp -d)
fi

# Checklist con progreso: hace falta una terminal y que no sea --plain/--dry-run.
if [ "$WANT_UI" -eq 1 ]; then
    UI=1
    # La salida de los pasos va al log: sin colores ahí.
    C_RED="" C_BLUE="" C_YELLOW="" C_DIM="" C_OFF=""
    # sudo una sola vez antes de los pasos (su salida está oculta) y se mantiene
    # vivo mientras corre el instalador.
    if ! sudo -n true 2>/dev/null; then
        printf '\n  %sAlgunos pasos usan sudo:%s\n' "$U_DIM" "$U_OFF"
        sudo -v || die "sudo is needed"
    fi
    (while kill -0 $$ 2>/dev/null; do sudo -n -v 2>/dev/null || true; sleep 30; done) &
    SUDO_KEEP=$!
fi

PROFILE_DIR="$REPO/profiles/$PROFILE"
[ -d "$PROFILE_DIR" ] || die "missing profile directory: $PROFILE_DIR"
# Bar colors (theme-mono, kitty, zsh, lsd, GTK, icons) shared by both profiles.
COMMON_DIR="$REPO/profiles/common"
VIRT="$(systemd-detect-virt 2>/dev/null || true)"
[ "$WANT_UI" -eq 1 ] || info "Profile: $PROFILE, distro: $DISTRO, virtualization: ${VIRT:-none}$([ "$DRY_RUN" -eq 1 ] && echo ', DRY RUN')"

# Both an AMD iGPU and an NVIDIA dGPU (PCI class 0x03xx = display controllers).
hybrid_amd_nvidia() {
    local dev amd=0 nvidia=0
    for dev in /sys/bus/pci/devices/*; do
        [[ "$(cat "$dev/class" 2>/dev/null)" == 0x03* ]] || continue
        case "$(cat "$dev/vendor" 2>/dev/null)" in
            0x1002) amd=1 ;;
            0x10de) nvidia=1 ;;
        esac
    done
    [ "$amd" -eq 1 ] && [ "$nvidia" -eq 1 ]
}

# The internal panel (eDP) is wired to the AMD GPU. False on ASUS laptops with
# the MUX in dGPU mode (asus-armoury gpu_mux_mode=0): there the panel hangs off
# the NVIDIA card and an AMD-primary Xorg would leave it black.
panel_on_amd() {
    local c
    for c in /sys/class/drm/card*-eDP-*; do
        [ -e "$c" ] || continue
        [ "$(cat "$c/status" 2>/dev/null)" = connected ] || continue
        [ "$(cat "$c/device/device/vendor" 2>/dev/null)" = 0x1002 ] && return 0
    done
    return 1
}

# ------------------------------------------------------------ packages: Kali
APT_PACKAGES=(
    xz-utils
    # X11 (enough for a Kali installed without a desktop)
    xserver-xorg xserver-xorg-input-all xserver-xorg-video-all xinit xauth x11-xserver-utils x11-xkb-utils xinput dbus-x11
    # desktop
    i3-wm i3lock kitty feh maim xclip xdotool libnotify-bin xdg-utils imagemagick
    adwaita-icon-theme hicolor-icon-theme fonts-dejavu-core brightnessctl
    # audio (PipeWire with the PulseAudio API that aylur-shell uses) and network
    pipewire pipewire-pulse wireplumber pavucontrol
    network-manager iw playerctl
    # terminal: zsh con plugins, powerlevel10k (lo clona install_p10k), bat, fzf
    zsh zsh-syntax-highlighting zsh-autosuggestions bat fzf
    # build tools
    git curl unzip ca-certificates build-essential pkg-config fontconfig python3 python3-venv
    # aylur-shell: links libxkbcommon, libpulse is dlopen'ed
    libxkbcommon-dev libpulse0
    # xcolor build deps
    libx11-xcb-dev libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcursor-dev
)
# Arch counterparts pam/libxcb come through base-devel/Xorg; ly is Kali-only.
APT_LY=(libpam0g-dev libxcb-xkb-dev)
# Local files/trash and USB volumes, plus image/video thumbnails. Deliberately
# omit gvfs-backends (network/cloud mounts) and the GNOME portal/desktop stack.
APT_NAUTILUS=(nautilus gvfs gvfs-fuse udisks2 shared-mime-info
    libgdk-pixbuf2.0-bin ffmpegthumbnailer)
APT_LAPTOP=(picom xss-lock policykit-1-gnome)
# theme-mono (both profiles): xsettingsd hands GTK its theme, icons and DPI;
# libadwaita follows color-scheme only through the settings portal
# (xdg-desktop-portal-gtk reads it from GSettings, dconf backend).
APT_THEME=(xsettingsd libglib2.0-bin dconf-gsettings-backend gsettings-desktop-schemas
    xdg-desktop-portal xdg-desktop-portal-gtk)

apt_has() { [ -n "$(apt-cache madison "$1" 2>/dev/null)" ]; }

# Lista sin nautilus cuando está desmarcado en el checklist (--no-nautilus).
without_nautilus() {
    local p
    for p in "$@"; do
        [ "$DO_NAUTILUS" -eq 0 ] && [ "$p" = nautilus ] && continue
        printf '%s\n' "$p"
    done
}

install_apt() {
    local pkgs p extras=()
    mapfile -t pkgs < <(without_nautilus "${APT_PACKAGES[@]}" "${APT_THEME[@]}")
    [ "$DO_NAUTILUS" -eq 0 ] || pkgs+=("${APT_NAUTILUS[@]}")
    [ "$PROFILE" = laptop ] && pkgs+=("${APT_LAPTOP[@]}")
    info "Installing packages with apt"
    run sudo apt-get "${APT_OPTS[@]}" update
    # Optional theme packages, only if this release has them: a missing package
    # aborts the whole apt-get install. adw-gtk3 falls back to the GitHub release
    # (install_adw_gtk3); papirus-icon-theme is what nosfeik-grey inherits from
    # when WhiteSur-dark is not installed (the laptop has WhiteSur).
    local optional=()
    [ "$DO_TERMINAL" -eq 0 ] || optional+=(lsd)
    [ "$DO_THEMES" -eq 0 ] || optional+=(adw-gtk3 adw-gtk3-theme)
    if [ "$PROFILE" = vm ] && [ "$DO_THEMES" -eq 1 ]; then optional+=(papirus-icon-theme); fi
    for p in "${optional[@]}"; do
        if apt_has "$p"; then
            extras+=("$p")
        else
            info "Package $p not available here; skipping it"
        fi
    done
    # Kali and Debian 13 split nm-connection-editor out of network-manager-gnome;
    # Debian 12 and Ubuntu 24.04 only have the latter.
    if apt-cache show nm-connection-editor >/dev/null 2>&1; then
        pkgs+=(nm-connection-editor)
    else
        pkgs+=(network-manager-gnome)
    fi
    # Both depend on "policykit-1-gnome | polkit-1-auth-agent". Kali dropped
    # policykit-1-gnome and apt then picks cinnamon (with LightDM) as the agent:
    # install mate-polkit first (the laptop profile starts it).
    local agent=policykit-1-gnome
    apt_has "$agent" || agent=mate-polkit
    [ "$PROFILE" = laptop ] && pkgs=("${pkgs[@]/#policykit-1-gnome/$agent}")
    # libnotify4 recommends a notification-daemon. If nothing provides it, apt picks
    # a whole desktop (Cinnamon + LightDM, or GNOME Shell + GDM), and apt 3 keeps
    # re-satisfying that recommendation on any later install or purge. dunst (400 kB)
    # provides it for good; it is blocked below so aylur-shell stays the server.
    run sudo env DEBIAN_FRONTEND=noninteractive apt-get "${APT_OPTS[@]}" install -y --no-install-recommends \
        dunst libnotify-bin libnotify4 "$agent"
    # Keep recommends off on subsequent transactions too: apt can otherwise
    # pull recommendations of already-installed Nautilus/portal packages back in.
    run sudo env DEBIAN_FRONTEND=noninteractive apt-get "${APT_OPTS[@]}" install -y --no-install-recommends "${pkgs[@]}"
    if [ "${#extras[@]}" -gt 0 ]; then
        run sudo env DEBIAN_FRONTEND=noninteractive apt-get "${APT_OPTS[@]}" install -y --no-install-recommends "${extras[@]}" \
            || warn "Paquetes opcionales no disponibles; se omiten. Log: $LOG"
    fi
    # Super+g opens x-www-browser. Firefox ESR only if there is no browser yet,
    # apart from the main list: a missing package would make the whole install fail.
    if ! have x-www-browser; then
        run sudo env DEBIAN_FRONTEND=noninteractive apt-get "${APT_OPTS[@]}" install -y --no-install-recommends firefox-esr \
            || warn "firefox-esr not available; install a browser for Super+g"
    fi
    if [ "$PROFILE" = laptop ]; then
        warn "asusctl is not packaged for Kali: Fn+F4/F5 (kbd-light, rog-profile) need it"
    fi
}

# dunst is installed only to satisfy apt (see above): never let D-Bus start it,
# or it would take org.freedesktop.Notifications away from aylur-shell.
block_dunst() {
    have dunst || [ "$DRY_RUN" -eq 1 ] || return 0
    info "Blocking dunst (aylur-shell is the notification server)"
    if [ "$DRY_RUN" -eq 1 ]; then
        run systemctl --user mask dunst.service
    elif ! systemctl --user mask dunst.service >/dev/null 2>&1; then
        run mkdir -p "$CONFIG_DIR/systemd/user"
        run ln -sf /dev/null "$CONFIG_DIR/systemd/user/dunst.service"
    fi
    write_file "$HOME/.local/share/dbus-1/services/org.knopwob.dunst.service" \
        "$(printf '[D-BUS Service]\nName=org.freedesktop.Notifications\nExec=/bin/false')"
}

# El kitty de Debian/Kali arranca su Python con -OO, pero los paquetes solo traen .pyc normales:
# sin los .opt-2.pyc cada ventana recompila ~60 módulos (1.5 s en una VM de 2 vCPU, 0.5 s con
# ellos). Los genero ahora y después de cada apt, porque una actualización de Python los invalida.
KITTY_PYC=/usr/local/sbin/nosfeik-kitty-pyc
kitty_bytecode() {
    have kitty || [ "$DRY_RUN" -eq 1 ] || return 0
    if [ "$DRY_RUN" -eq 1 ]; then
        run sudo install -m 755 "(script de compileall -OO)" "$KITTY_PYC"
        run sudo tee /etc/apt/apt.conf.d/90nosfeik-kitty-pyc "<<< DPkg::Post-Invoke { \"$KITTY_PYC\"; };"
        run sudo "$KITTY_PYC"
        return
    fi
    local tmp
    tmp=$(mktemp "$WORK_DIR/pyc.XXXXXX")
    cat >"$tmp" <<'EOF'
#!/bin/sh
# nosfeik-dotfiles-bar: bytecode -OO para kitty (lo llama apt después de cada instalación).
command -v python3 >/dev/null 2>&1 && [ -d /usr/lib/kitty ] || exit 0
stdlib=$(python3 -c 'import sysconfig; print(sysconfig.get_path("stdlib"))') || exit 0
python3 -OO -m compileall -q -j0 -x '/test/' /usr/lib/kitty "$stdlib" >/dev/null 2>&1 || true
EOF
    if ! cmp -s "$tmp" "$KITTY_PYC"; then
        atomic_install 755 "$tmp" "$KITTY_PYC" sudo
    fi
    rm -f "$tmp"
    write_file /etc/apt/apt.conf.d/90nosfeik-kitty-pyc "DPkg::Post-Invoke { \"$KITTY_PYC\"; };" sudo
    run sudo "$KITTY_PYC"
}

# ------------------------------------------------------------ packages: Arch
# Parity: Kali xserver-xorg pulls drivers; x11-xserver-utils/x11-xkb-utils
# bundle the xorg-* tools. dbus-x11 supplies dbus-launch (Arch: dbus).
# xcolor is built with cargo on Kali; Nerd Fonts are downloaded there.
# Arch's libx11/libxcb/libxcursor include headers (Kali: corresponding -dev).
# python3-venv is only needed for Kali's Zig; Arch keeps its display manager.
# dunst/libnotify4 only satisfy apt's notification-daemon recommendation.
# Kali firefox-esr uses x-www-browser; Arch uses the existing xdg browser.
PACMAN_PACKAGES=(
    # X11
    xorg-server xorg-xinit xorg-xauth xorg-xrdb xorg-xrandr xorg-xsetroot xorg-xinput
    xorg-xset xorg-xrefresh xorg-setxkbmap xorg-xkbcomp dbus
    # desktop
    i3-wm i3lock kitty feh maim xclip xdotool libnotify xdg-utils imagemagick nautilus
    xcolor polkit-gnome adwaita-icon-theme hicolor-icon-theme ttf-dejavu brightnessctl
    # audio (PipeWire with the PulseAudio API that aylur-shell uses) and network
    pipewire wireplumber pipewire-pulse pavucontrol playerctl
    networkmanager nm-connection-editor iw
    # terminal: zsh con plugins, powerlevel10k (lo clona install_p10k), bat, fzf
    zsh zsh-syntax-highlighting zsh-autosuggestions bat fzf
    # build tools; aylur-shell links libxkbcommon, libpulse is dlopen'ed
    git curl unzip xz ca-certificates fontconfig python base-devel pkgconf libxkbcommon libpulse
)
PACMAN_FONTS=(ttf-ubuntu-nerd ttf-mononoki-nerd ttf-jetbrains-mono-nerd ttf-hack-nerd)
PACMAN_LAPTOP=(picom xss-lock asusctl)
# theme-mono (both profiles), see APT_THEME.
PACMAN_THEME=(xsettingsd glib2 dconf gsettings-desktop-schemas
    xdg-desktop-portal xdg-desktop-portal-gtk)

install_pacman() {
    local pkgs extras=()
    mapfile -t pkgs < <(without_nautilus "${PACMAN_PACKAGES[@]}" "${PACMAN_THEME[@]}")
    [ "$PROFILE" = laptop ] && pkgs+=("${PACMAN_LAPTOP[@]}")
    [ "$DO_FONTS" -eq 0 ] || extras+=("${PACMAN_FONTS[@]}")
    [ "$DO_TERMINAL" -eq 0 ] || extras+=(lsd)
    [ "$DO_THEMES" -eq 0 ] || extras+=(adw-gtk-theme)
    if [ "$PROFILE" = vm ] && [ "$DO_THEMES" -eq 1 ]; then extras+=(papirus-icon-theme); fi
    # rust and rustup conflict: keep whichever provides cargo already.
    if have rustup; then
        :
    elif ! have cargo; then
        pkgs+=(rust)
    fi
    case "$VIRT" in
        oracle) pkgs+=(virtualbox-guest-utils) ;;
        vmware) pkgs+=(open-vm-tools gtkmm3) ;;
    esac
    info "Installing packages with pacman"
    # Expand Includes, retaining repositories, but override a user XferCommand or
    # DisableDownloadTimeout. curl bounds each transfer without killing pacman
    # during extraction/hooks. No -Sy/-Syu or AUR/yay/makepkg here.
    local conf="$WORK_DIR/pacman.conf"
    if [ "$DRY_RUN" -eq 0 ]; then
        pacman-conf >"$WORK_DIR/pacman.base"
        sed -e '/^[[:space:]]*XferCommand[[:space:]]*=/d' \
            -e '/^[[:space:]]*DisableDownloadTimeout[[:space:]]*$/d' \
            -e '/^[[:space:]]*\[options\][[:space:]]*$/a XferCommand = /usr/bin/curl -fsSL --connect-timeout 20 --max-time 1800 --speed-limit 1024 --speed-time 60 --retry 3 --retry-delay 2 --retry-max-time 1800 -o %o %u' \
            "$WORK_DIR/pacman.base" >"$conf"
        if ! have curl; then
            # Fresh Arch may only have libcurl. Bootstrap curl with pacman's
            # native connect/low-speed timeouts and mirror failover enabled.
            sed '/^XferCommand[[:space:]]*=/d' "$conf" >"$WORK_DIR/pacman.bootstrap"
            run sudo pacman --config "$WORK_DIR/pacman.bootstrap" -S --needed --noconfirm curl
        fi
    else
        conf='<pacman.conf temporal con curl acotado>'
    fi
    run sudo pacman --config "$conf" -S --needed --noconfirm "${pkgs[@]}"
    if [ "${#extras[@]}" -gt 0 ]; then
        run sudo pacman --config "$conf" -S --needed --noconfirm "${extras[@]}" \
            || warn "Fuentes/temas opcionales no disponibles; se omiten. Log: $LOG"
    fi
}

# ------------------------------------------------------------ rust
setup_rust() {
    if [ "$DISTRO" = arch ]; then
        if have rustup; then
            if [ "$DRY_RUN" -eq 1 ] || ! rustup run stable rustc --version >/dev/null 2>&1; then
                net_retry rustup toolchain install stable --profile minimal
            fi
            net_retry rustup default stable
        elif ! have cargo && [ "$DRY_RUN" -eq 0 ]; then
            die "cargo not found: install rust (pacman -S rust) or drop --no-packages"
        fi
        return
    fi
    # Kali: install stable only when absent; reruns do not update/download it.
    if ! have rustup; then
        info "Installing Rust with rustup"
        local script="$WORK_DIR/rustup.sh"
        fetch --proto '=https' --tlsv1.2 -fsSL -o "$script" https://sh.rustup.rs
        net_retry sh "$script" -y --profile minimal --default-toolchain stable --no-modify-path
    fi
    if [ "$DRY_RUN" -eq 1 ] || ! rustup run stable rustc --version >/dev/null 2>&1; then
        net_retry rustup toolchain install stable --profile minimal
    fi
    net_retry rustup default stable
}

# ------------------------------------------------------------ aylur-shell, xcolor
install_shell() {
    info "Building aylur-shell"
    run timeout --kill-after=10s 2h cargo build --release --locked --manifest-path "$REPO/shell/Cargo.toml"
    local built="$REPO/shell/target/release/aylur-shell"
    if [ "$DRY_RUN" -eq 0 ] && cmp -s "$built" "$BIN_DIR/aylur-shell"; then
        info "$BIN_DIR/aylur-shell already up to date"
    else
        # Install next to it and rename: works while the old binary is running.
        atomic_install 755 "$built" "$BIN_DIR/aylur-shell" sudo
        if pgrep -x aylur-shell >/dev/null; then
            info "aylur-shell is running: restart it to use the new build (Ctrl+Shift+R / Super+Ctrl+Alt+B)"
        fi
    fi
    # eww and bar-daemon from older versions of this repo
    if [ -e "$BIN_DIR/eww" ] || [ -e "$BIN_DIR/bar-daemon" ]; then
        info "Removing eww and bar-daemon (replaced by aylur-shell)"
        run pkill -x eww || true
        run pkill -x bar-daemon || true
        run sudo rm -f "$BIN_DIR/eww" "$BIN_DIR/bar-daemon"
    fi
}

install_xcolor() {
    if have xcolor; then
        info "xcolor already installed"
        return
    fi
    if [ "$DISTRO" = arch ] && [ "$DO_PACKAGES" -eq 1 ]; then
        return # installed with pacman
    fi
    info "Building xcolor (color picker)"
    net_retry cargo install --locked xcolor --root "$SRC_DIR/xcolor"
    atomic_install 755 "$SRC_DIR/xcolor/bin/xcolor" "$BIN_DIR/xcolor" sudo
}

# ------------------------------------------------------------ fonts (Kali)
install_font() { # <zip name> <fc family>
    local dir="$FONT_DIR/$1NerdFont" tmp
    # .version records what this script installed, so bumping
    # NERD_FONTS_VERSION also updates existing installs.
    if [ "$(cat "$dir/.version" 2>/dev/null)" = "$NERD_FONTS_VERSION" ]; then
        info "Font '$2' $NERD_FONTS_VERSION already installed"
        return
    fi
    if [ ! -d "$dir" ] && fc-list : family 2>/dev/null | grep -qi "^$2"; then
        info "Font '$2' already installed elsewhere; leaving it as is"
        return
    fi
    info "Installing font '$2' $NERD_FONTS_VERSION"
    # .tar.xz instead of .zip: same fonts, 20x smaller (JetBrainsMono.zip is
    # 127 MB and looked frozen on slow connections; the .tar.xz is 6 MB).
    local url="https://github.com/ryanoasis/nerd-fonts/releases/download/$NERD_FONTS_VERSION/$1.tar.xz"
    if [ "$DRY_RUN" -eq 1 ]; then
        fetch -fL -o "/tmp/$1.tar.xz" "$url"
        run tar -xJf "/tmp/$1.tar.xz" -C "$dir" --wildcards '*.ttf'
        return
    fi
    tmp="$(mktemp -d "$WORK_DIR/download.XXXXXX")"
    # Progress bar, retries, and give up if it stalls under 1 KB/s for 60 s.
    if ! fetch -fL --progress-bar -o "$tmp/$1.tar.xz" "$url"; then
        warn "Could not download font '$2'; skipping it (run install.sh again later)"
        rm -rf "$tmp"
        return
    fi
    mkdir -p "$tmp/font"
    tar -xJf "$tmp/$1.tar.xz" -C "$tmp/font" --wildcards '*.ttf'
    echo "$NERD_FONTS_VERSION" > "$tmp/font/.version"
    publish_dir "$tmp/font" "$dir"
    rm -rf "$tmp"
}

# Phosphor Bold: the line icons of the vertical bar (Ambxst's icon font), in
# the weight that matches the bar's bold text. Pinned to the
# phosphor-icons/web v2.1.1 file and its sha256.
PHOSPHOR_URL="https://raw.githubusercontent.com/phosphor-icons/web/v2.1.1/src/bold/Phosphor-Bold.ttf"
PHOSPHOR_SHA256="10a0a1cb4f8156a420f9f84cf34c4e9871e58ed2ddea1f6a8079ad07243a7fb2"
install_phosphor() {
    if [ -f "$FONT_DIR/Phosphor-Bold.ttf" ] && \
        [ "$(sha256sum "$FONT_DIR/Phosphor-Bold.ttf" | cut -d' ' -f1)" = "$PHOSPHOR_SHA256" ]; then
        info "Font 'Phosphor-Bold' already installed"
        return
    fi
    if fc-list : family 2>/dev/null | tr -d '\134' | grep -qx "Phosphor-Bold"; then
        info "Font 'Phosphor-Bold' already installed"
        return
    fi
    info "Installing font 'Phosphor-Bold' (icons)"
    if [ "$DRY_RUN" -eq 1 ]; then
        fetch -fsSL -o "$FONT_DIR/Phosphor-Bold.ttf" "$PHOSPHOR_URL"
        return
    fi
    local tmp
    tmp="$(mktemp -d "$WORK_DIR/download.XXXXXX")"
    fetch -fsSL -o "$tmp/Phosphor-Bold.ttf" "$PHOSPHOR_URL"
    if [ "$(sha256sum "$tmp/Phosphor-Bold.ttf" | cut -d' ' -f1)" != "$PHOSPHOR_SHA256" ]; then
        rm -rf "$tmp"
        die "Phosphor-Bold.ttf: sha256 does not match"
    fi
    atomic_install 644 "$tmp/Phosphor-Bold.ttf" "$FONT_DIR/Phosphor-Bold.ttf"
    rm -rf "$tmp"
}

install_fonts() {
    run mkdir -p "$FONT_DIR"
    optional install_phosphor
    optional install_font Ubuntu "Ubuntu Nerd Font"
    optional install_font Mononoki "Mononoki Nerd Font"
    optional install_font Hack "Hack Nerd Font" # i3/scripts/take_edit_copy.sh
    optional install_font JetBrainsMono "JetBrainsMono Nerd Font" # kitty (profiles/common/kitty/base.conf)
    run fc-cache -f "$FONT_DIR"
}

# ------------------------------------------------------------ themes (theme-mono)
# First directory holding the icon/GTK theme <name>, as GTK searches them.
find_theme() { # <icons|themes> <name>
    local d
    for d in "$HOME/.$1" "${XDG_DATA_HOME:-$HOME/.local/share}/$1" /usr/local/share/"$1" /usr/share/"$1"; do
        if [ -d "$d/$2" ]; then
            echo "$d/$2"
            return 0
        fi
    done
    return 1
}

# <owner/repo> <key>: every value of "<key>" in the latest release (no jq).
github_latest() {
    fetch -fsSL "https://api.github.com/repos/$1/releases/latest" \
        | sed -n "s/.*\"$2\": *\"\([^\"]*\)\".*/\1/p"
}

# Base of nosfeik-dark and nosfeik-light, which import
# /usr/share/themes/adw-gtk3{-dark,}. Packaged on Arch (adw-gtk-theme); on
# Kali, if apt has no package, from the upstream release.
install_adw_gtk3() {
    if [ -d /usr/share/themes/adw-gtk3 ] && [ -d /usr/share/themes/adw-gtk3-dark ]; then
        info "GTK theme adw-gtk3 found in /usr/share/themes"
        return
    fi
    info "Installing the GTK theme adw-gtk3 from GitHub (lassekongo83/adw-gtk3)"
    if [ "$DRY_RUN" -eq 1 ]; then
        fetch -fsSL -o /tmp/adw-gtk3.tar.xz "<latest adw-gtk3*.tar.xz>"
        run sudo cp -r adw-gtk3 adw-gtk3-dark /usr/share/themes/
        return
    fi
    local url tmp light dark
    url="$( (github_latest lassekongo83/adw-gtk3 browser_download_url || true) | grep '\.tar\.xz$' | head -n 1 || true)"
    if [ -z "$url" ]; then
        warn "Could not find the adw-gtk3 release: GTK3 apps keep their default theme"
        return
    fi
    tmp="$(mktemp -d "$WORK_DIR/download.XXXXXX")"
    if fetch -fsSL -o "$tmp/adw-gtk3.tar.xz" "$url" && tar -xJf "$tmp/adw-gtk3.tar.xz" -C "$tmp"; then
        light="$(find "$tmp" -maxdepth 2 -type d -name adw-gtk3 | head -n 1)"
        dark="$(find "$tmp" -maxdepth 2 -type d -name adw-gtk3-dark | head -n 1)"
        if [ -n "$light" ] && [ -n "$dark" ]; then
            publish_dir "$light" /usr/share/themes/adw-gtk3 sudo
            publish_dir "$dark" /usr/share/themes/adw-gtk3-dark sudo
        else
            warn "adw-gtk3 and adw-gtk3-dark not found in $url"
        fi
    else
        warn "Could not download adw-gtk3 from $url"
    fi
    rm -rf "$tmp"
}

# nosfeik-grey takes its folders from kora-pgrey (bikass/kora). Not packaged
# in Kali or Arch: download it if no theme directory has it.
KORA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/icons/kora-pgrey"
install_kora_pgrey() {
    local found
    if found="$(find_theme icons kora-pgrey)" && [ -z "$(find "$found/" -xtype l -print -quit)" ]; then
        info "Icon theme kora-pgrey found in $found"
        return
    fi
    info "Installing the icon theme kora-pgrey from GitHub (bikass/kora)"
    if [ "$DRY_RUN" -eq 1 ]; then
        fetch -fsSL -o /tmp/kora.tar.gz "<latest bikass/kora tarball>"
        run tar -xzf /tmp/kora.tar.gz --wildcards '*/kora-pgrey/*' '*/kora/*'
        run mv kora "$(dirname "$KORA_DIR")/kora"
        run mv kora-pgrey "$KORA_DIR"
        return
    fi
    local url tmp src
    url="$( (github_latest bikass/kora tarball_url || true) | head -n 1)"
    if [ -z "$url" ]; then
        warn "Could not find the kora release: nosfeik-grey uses the folders of the themes it inherits"
        return
    fi
    tmp="$(mktemp -d "$WORK_DIR/download.XXXXXX")"
    if fetch -fsSL -o "$tmp/kora.tar.gz" "$url" \
        && tar -xzf "$tmp/kora.tar.gz" -C "$tmp" --wildcards '*/kora-pgrey/*' '*/kora/*'; then
        src="$(find "$tmp" -mindepth 2 -maxdepth 2 -type d -name kora-pgrey | head -n 1)"
        if [ -n "$src" ]; then
            # pgrey links to ../kora (including places/symbolic). Publish the
            # matching base from the same release before exposing those links.
            publish_dir "$(dirname "$src")/kora" "$(dirname "$KORA_DIR")/kora"
            publish_dir "$src" "$KORA_DIR"
        else
            warn "kora-pgrey not found in $url"
        fi
    else
        warn "Could not download kora from $url"
    fi
    rm -rf "$tmp"
}

# ~/.local/share/icons/nosfeik-grey is a real directory: index.theme from the
# repo and the Places folders linked to wherever kora-pgrey is installed.
link_nosfeik_icons() {
    local dst="${XDG_DATA_HOME:-$HOME/.local/share}/icons/nosfeik-grey" kora sub
    real_dir "$dst"
    link "$COMMON_DIR/icons/nosfeik-grey/index.theme" "$dst/index.theme"
    if ! kora="$(find_theme icons kora-pgrey)"; then
        if [ "$DRY_RUN" -eq 1 ]; then
            info "(dry run: would link $dst/places/scalable{,@2} to $KORA_DIR/places once downloaded)"
        else
            warn "kora-pgrey is not installed: nosfeik-grey uses the folders of the themes it inherits"
        fi
        return
    fi
    for sub in scalable scalable@2; do
        if [ -d "$kora/places/$sub" ]; then
            link "$kora/places/$sub" "$dst/places/$sub"
        fi
    done
}

# ------------------------------------------------------------ configs
link_configs() {
    info "Linking configs (backups go to $BACKUP_DIR)"
    link "$REPO/i3" "$CONFIG_DIR/i3"
    # Only eww/assets is left from the eww config: aylur-shell reads it from
    # ~/.config/eww/assets and writes the launcher thumbnail there.
    link "$REPO/eww" "$CONFIG_DIR/eww"

    real_dir "$CONFIG_DIR/i3-local"
    link "$PROFILE_DIR/i3.conf" "$CONFIG_DIR/i3-local/profile.conf"
    link "$PROFILE_DIR/bin" "$CONFIG_DIR/i3-local/bin"
    # Bar palette in kitty, zsh, lsd and GTK, following the bar's light/dark
    # mode (X11 session only; profiles/common, both profiles).
    link "$COMMON_DIR/bin/theme-mono" "$CONFIG_DIR/i3-local/theme-mono"
    link "$COMMON_DIR/bin/session-exec" "$CONFIG_DIR/i3-local/session-exec"
    setup_vm_kitty_desktops
    # aylur-shell runs ~/.config/aylur-shell/on-theme when its theme changes.
    real_dir "$CONFIG_DIR/aylur-shell"
    link "$COMMON_DIR/bin/on-theme" "$CONFIG_DIR/aylur-shell/on-theme"
    link "$COMMON_DIR/kitty" "$CONFIG_DIR/i3-local/kitty"
    # shellcheck disable=SC2016 # expanded by the login shell, not here
    local line='[ -d "$HOME/.config/i3-local/kitty" ] && export KITTY_CONFIG_DIRECTORY="$HOME/.config/i3-local/kitty"'
    if ! grep -qxF "$line" "$HOME/.xprofile" 2>/dev/null; then
        if [ "$DRY_RUN" -eq 1 ]; then
            dry
            printf 'append to %s: %s\n' "$HOME/.xprofile" "$line"
        else
            write_file "$HOME/.xprofile" "$(cat "$HOME/.xprofile" 2>/dev/null || true)
$line"
        fi
    fi
    link "$COMMON_DIR/shell" "$CONFIG_DIR/i3-local/shell"
    # zsh, powerlevel10k, bat y lsd. Lo personal de cada máquina va en
    # ~/.zshrc.local (no está en el repo); se crea vacío si no existe.
    if [ "$DO_TERMINAL" -eq 1 ]; then
        link "$COMMON_DIR/shell/zshrc" "$HOME/.zshrc"
        link "$COMMON_DIR/shell/p10k.zsh" "$HOME/.p10k.zsh"
        if [ ! -e "$HOME/.zshrc.local" ]; then
            if [ "$DRY_RUN" -eq 1 ]; then
                dry
                printf 'write %s\n' "$HOME/.zshrc.local"
            else
                write_file "$HOME/.zshrc.local" '# Lo personal de esta máquina (PATH, alias, llaves). No está en el repo.'
                chmod 600 "$HOME/.zshrc.local"
            fi
        fi
        real_dir "$CONFIG_DIR/bat"
        link "$COMMON_DIR/bat/config" "$CONFIG_DIR/bat/config"
        # lsd: config.yaml del repo (theme: custom); colors.yaml lo escribe theme-mono.
        real_dir "$CONFIG_DIR/lsd"
        link "$COMMON_DIR/lsd/config.yaml" "$CONFIG_DIR/lsd/config.yaml"
    fi
    real_dir "$HOME/.local/share/themes"
    local gtheme
    for gtheme in "$COMMON_DIR"/themes/*/; do
        link "${gtheme%/}" "$HOME/.local/share/themes/$(basename "$gtheme")"
    done
    real_dir "$HOME/.local/share/icons"
    link_nosfeik_icons
    # Template for theme-mono's xsettingsd.conf (DPI, cursor and fonts per profile).
    real_dir "$CONFIG_DIR/xsettingsd"
    link "$PROFILE_DIR/xsettingsd.conf" "$CONFIG_DIR/xsettingsd/xsettingsd.conf"
    # Per-machine files from before the profiles; with them the binds load twice.
    local old
    for old in laptop.conf vm.conf; do
        if [ -e "$CONFIG_DIR/i3-local/$old" ] || [ -L "$CONFIG_DIR/i3-local/$old" ]; then
            backup "$CONFIG_DIR/i3-local/$old"
        fi
    done

    if [ "$PROFILE" = laptop ]; then
        # Older installs linked ~/.config/picom to the repo's picom/ (now removed).
        real_dir "$CONFIG_DIR/picom"
        link "$PROFILE_DIR/picom.conf" "$CONFIG_DIR/picom/picom.conf"
    elif [ -L "$CONFIG_DIR/picom/picom.conf" ]; then
        local picom_target
        picom_target=$(readlink -m -- "$CONFIG_DIR/picom/picom.conf")
        case "$picom_target" in
            "$REPO"/profiles/vm/*) run rm -- "$CONFIG_DIR/picom/picom.conf" ;;
        esac
    fi
    link "$PROFILE_DIR/Xresources" "$HOME/.Xresources"
}

# Override vendor desktop entries too: their Exec may use /usr/bin/kitty,
# bypassing PATH. Preserve arguments, field codes, MIME types and actions.
setup_vm_kitty_desktops() {
    local name src dst content wrapper
    wrapper="$CONFIG_DIR/i3-local/bin/kitty"
    # Desktop Exec quoting also needs to survive the launcher's sh -c.
    # Standard XDG paths have no such characters; fail rather than misquote.
    if [[ "$wrapper" == *[\"\`\$\\%]* ]]; then
        die "Unsupported character in kitty desktop wrapper path: $wrapper"
    fi
    for name in kitty.desktop kitty-open.desktop; do
        src="/usr/share/applications/$name"
        dst="${XDG_DATA_HOME:-$HOME/.local/share}/applications/$name"
        if [ "$PROFILE" = vm ] && [ "$VIRT" = oracle ]; then
            if [ ! -f "$src" ]; then
                if [ "$name" = kitty.desktop ]; then
                    warn "No se encontró $src; vuelve a ejecutar install.sh después de instalar kitty"
                fi
                continue
            fi
            content=$(awk -v wrapper="$wrapper" '
                /^Exec=(\/usr\/bin\/)?kitty([[:space:]]|$)/ {
                    sub(/=(\/usr\/bin\/)?kitty/, "=\"" wrapper "\"")
                }
                { print }
            ' "$src")
            if { [ -e "$dst" ] || [ -L "$dst" ]; } &&
                    ! grep -qxF '# nosfeik-vm-kitty: managed by install.sh' "$dst"; then
                backup "$dst"
            fi
            write_file "$dst" "# nosfeik-vm-kitty: managed by install.sh
$content"
        elif grep -qxF '# nosfeik-vm-kitty: managed by install.sh' "$dst" 2>/dev/null; then
            run rm -f "$dst"
        fi
    done
}

# ------------------------------------------------------------ wallpaper
# ~/.config/wallpapers holds the images shown by the wallpaper picker;
# ~/.config/wallpaper is a symlink to the selected one (feh reads it).
setup_wallpapers() {
    local wall_dir="$CONFIG_DIR/wallpapers" wallpaper="$CONFIG_DIR/wallpaper" f src first
    if [ -d "$wallpaper" ] && [ ! -L "$wallpaper" ] && [ ! -e "$wall_dir" ]; then
        info "Moving the folder $wallpaper to $wall_dir"
        run mv "$wallpaper" "$wall_dir"
    fi
    if [ -z "$(find "$wall_dir" -maxdepth 1 -type f -print -quit 2>/dev/null)" ]; then
        info "Copying Aylur's wallpapers to $wall_dir"
        run mkdir -p "$wall_dir"
        for f in "$REPO"/eww/assets/wallpapers/*; do
            atomic_install 644 "$f" "$wall_dir/aylur-$(basename "$f")"
        done
    fi
    if [ ! -e "$wallpaper" ]; then
        first="$wall_dir/aylur-7.jpeg"
        if [ ! -e "$first" ] && [ "$DRY_RUN" -eq 0 ]; then
            first="$(find "$wall_dir" -maxdepth 1 -type f | sort | sed -n '1p')"
        fi
        info "Selecting $first as wallpaper"
        if [ "$DRY_RUN" -eq 1 ]; then
            run ln -sfn "$first" "$wallpaper"
        elif [ -n "$first" ] && [ -f "$first" ]; then
            link "$first" "$wallpaper"
        else
            warn "No hay wallpapers válidos; no se crea un enlace roto"
        fi
    fi
    if [ -d "$wallpaper" ] && [ ! -L "$wallpaper" ]; then
        warn "$wallpaper is a folder; move its images to $wall_dir to use the picker"
        src="$(find "$wallpaper" -maxdepth 1 -type f \( -iname '*.jpg' -o -iname '*.jpeg' -o -iname '*.png' \) | sort | sed -n '1p')"
    else
        src="$wallpaper"
    fi
    # The launcher's search box uses assets/wallpaper.png as background. A small
    # copy is enough; aylur-shell regenerates it when the picker changes the wallpaper.
    local thumb="$REPO/eww/assets/wallpaper.png" im=convert
    have magick && im=magick
    [ -n "$src" ] && [ -f "$src" ] || src="$REPO/eww/assets/wallpapers/7.jpeg"
    if [ -f "$thumb" ] && [ "$thumb" -nt "$src" ]; then
        info "Launcher wallpaper thumbnail already up to date"
        return
    fi
    if [ "$DRY_RUN" -eq 1 ]; then
        run "$im" -quiet "${src}[0]" -resize '640x>' -strip "png:$thumb"
    else
        local tmp
        tmp=$(mktemp "$WORK_DIR/wallpaper.XXXXXX")
        if [ -z "$src" ] || ! "$im" -quiet "${src}[0]" -resize '640x>' -strip "png:$tmp"; then
            warn "Could not read $wallpaper; using Aylur's wallpaper for the launcher"
            "$im" -quiet "$REPO/eww/assets/wallpapers/7.jpeg" -resize '640x>' -strip "png:$tmp"
        fi
        atomic_install 644 "$tmp" "$thumb"
        rm -f "$tmp"
    fi
}

# ------------------------------------------------------------ VM guest tools
setup_vm_guest() {
    case "$VIRT" in
        oracle)
            # Debian/Kali's virtualbox-guest-x11 has no VBoxClient-all: its
            # Xsession.d script (98vboxadd-xclient) starts the VBoxClient services.
            if have VBoxClient-all || have VBoxClient; then
                info "VirtualBox guest utilities found ($(have VBoxClient-all && echo VBoxClient-all || echo VBoxClient))"
            elif [ "$DISTRO" = kali ] && [ "$DO_PACKAGES" -eq 1 ]; then
                info "VirtualBox detected: installing guest utilities (VBoxClient)"
                run sudo env DEBIAN_FRONTEND=noninteractive apt-get "${APT_OPTS[@]}" install -y --no-install-recommends virtualbox-guest-x11 \
                    || warn "virtualbox-guest-x11 not available; install the Guest Additions from the VirtualBox menu"
            elif [ "$DISTRO" = arch ] && [ "$DO_PACKAGES" -eq 1 ]; then
                : # virtualbox-guest-utils was installed with pacman
            else
                warn "VBoxClient-all not found: install the VirtualBox Guest Additions (clipboard, resize)"
            fi
            if [ "$DISTRO" = arch ] && { have VBoxClient-all || have VBoxClient || [ "$DO_PACKAGES" -eq 1 ]; }; then
                run sudo systemctl enable --now vboxservice.service
            fi
            info "Resize follows the VM window with $CONFIG_DIR/i3-local/bin/vbox-autofit (started by the profile)"
            ;;
        vmware)
            if [ "$DISTRO" = kali ] && [ "$DO_PACKAGES" -eq 1 ]; then
                info "VMware detected: installing open-vm-tools-desktop"
                run sudo env DEBIAN_FRONTEND=noninteractive apt-get "${APT_OPTS[@]}" install -y --no-install-recommends open-vm-tools-desktop
            elif [ "$DISTRO" = arch ] && { have vmware-user-suid-wrapper || [ "$DO_PACKAGES" -eq 1 ]; }; then
                run sudo systemctl enable --now vmtoolsd.service
            fi
            have vmware-user-suid-wrapper || [ "$DO_PACKAGES" -eq 1 ] \
                || warn "vmware-user-suid-wrapper not found: install open-vm-tools for resize and clipboard"
            # vmware-user resizes the screen to the VM window and shares the
            # clipboard; the profile is loaded with every *.conf in i3-local.
            write_file "$CONFIG_DIR/i3-local/vmware.conf" \
"# Written by install.sh: VMware guest (resize to the window, clipboard).
exec --no-startup-id vmware-user-suid-wrapper"
            ;;
        none|"")
            warn "No hypervisor detected: the vm profile expects VirtualBox (VBoxClient-all, output Virtual-1)"
            ;;
        *)
            warn "Hypervisor '$VIRT' is not handled: the vm profile expects VirtualBox; set up resize by hand"
            ;;
    esac
}

# ------------------------------------------------------------ laptop: hybrid GPU
setup_laptop_gpu() {
    # Containers can expose the host's PCI devices without running systemd.
    if [ "$DRY_RUN" -eq 0 ] && [ ! -d /run/systemd/system ]; then
        info "No running systemd: skipping the GPU guard"
        return
    fi
    if ! hybrid_amd_nvidia; then
        info "No AMD iGPU + NVIDIA dGPU pair: skipping the GPU guard"
        return
    fi
    # gpu-primary-guard runs at every boot before the display manager and
    # writes $XORG_GPU_CONF only when the panel is wired to the AMD GPU (MUX
    # hybrid). Switching the MUX later therefore never leaves the panel black.
    local src="$REPO/profiles/laptop/system"
    if panel_on_amd; then
        info "Internal panel on the AMD GPU: Xorg will run on it"
    else
        info "Internal panel on the NVIDIA GPU (MUX in dGPU mode): Xorg stays on NVIDIA until the MUX is hybrid"
    fi
    if [ "$DO_GPU_GUARD" -eq 0 ]; then
        info "Skipped gpu-primary-guard"
        return
    fi
    atomic_install 755 "$src/gpu-primary-guard" /usr/local/bin/gpu-primary-guard sudo
    atomic_install 644 "$src/gpu-primary-guard.service" /etc/systemd/system/gpu-primary-guard.service sudo
    run sudo systemctl daemon-reload
    run sudo systemctl enable gpu-primary-guard.service
    run sudo /usr/local/bin/gpu-primary-guard
    # Let the kernel runtime-suspend the RTX if the driver allows it. With
    # nvidia-open 620 on the GA605KP it reports runtime D3 as unsupported, so
    # in practice the idle dGPU sits in P8 (~3.6 W) instead of P2 (~12 W).
    atomic_install 644 "$src/80-nvidia-pm.rules" /etc/udev/rules.d/80-nvidia-pm.rules sudo
}

# ------------------------------------------------------------ login manager
# The session file the display manager lists; i3-wm ships it, but make sure.
ensure_i3_session() {
    if [ -e /usr/share/xsessions/i3.desktop ]; then
        info "/usr/share/xsessions/i3.desktop present"
        return
    fi
    write_file /usr/share/xsessions/i3.desktop "[Desktop Entry]
Name=i3
Comment=improved dynamic tiling window manager
Exec=i3
TryExec=i3
Type=Application
X-LightDM-DesktopName=i3
DesktopNames=i3
Keywords=tiling;wm;windowmanager;window;manager;" sudo
}

check_display_manager() {
    local dm=""
    if [ -L /etc/systemd/system/display-manager.service ]; then
        dm="$(basename "$(readlink /etc/systemd/system/display-manager.service)" .service)"
    fi
    if [ -z "$dm" ] && systemctl list-units --all 'ly@*' 2>/dev/null | grep -q 'ly@'; then
        dm=ly
    fi
    ensure_i3_session
    # startx with an explicit client bypasses .xinitrc. Use plain startx so the
    # same .xprofile read by ly and Kali's DM also reaches the tty session.
    if { [ -e "$HOME/.xinitrc" ] || [ -L "$HOME/.xinitrc" ]; } &&
            ! grep -qxF '# nosfeik-xinit: managed by install.sh' "$HOME/.xinitrc"; then
        backup "$HOME/.xinitrc"
    fi
    # shellcheck disable=SC2016 # expanded by xinit, not the installer
    write_file "$HOME/.xinitrc" '#!/bin/sh
# nosfeik-xinit: managed by install.sh
# Entorno compartido con las sesiones del gestor de login.
# shellcheck source=/dev/null
[ ! -f "$HOME/.xprofile" ] || . "$HOME/.xprofile"
[ ! -f "$HOME/.Xresources" ] || xrdb -merge "$HOME/.Xresources"
# Conserva los hooks de Arch (dbus, DISPLAY/XAUTHORITY para systemd de usuario).
for hook in /etc/X11/xinit/xinitrc.d/*.sh; do
    # shellcheck disable=SC1090
    [ ! -r "$hook" ] || . "$hook"
done
exec i3'
    if [ -n "$dm" ]; then
        info "Display manager: $dm (kept). Pick the i3 session there."
    else
        warn "No hay gestor de login activo: entra en una tty y ejecuta 'startx' (o activa gdm/sddm/lightdm/ly)"
    fi
}

# Ly's own session search path hides the distro's debug entry without modifying
# /usr/share/xsessions. Other installed X11 sessions remain available.
configure_ly_sessions() {
    local desktop config
    run sudo mkdir -p /etc/ly/xsessions /etc/ly/i3-session
    for desktop in /usr/share/xsessions/*.desktop; do
        [ -f "$desktop" ] || continue
        case "${desktop##*/}" in i3.desktop|i3-with-shmlog.desktop) continue ;; esac
        run sudo ln -sfn "$desktop" "/etc/ly/xsessions/${desktop##*/}"
    done
    # Ly 1.3.2 selects the last discovered session for a first-time user
    # (Session.zig addedSession). Discover plain i3 last, after the other X11
    # sessions. Keep the debug entry out of both directories.
    # Also works in a dry run before i3-wm has been installed.
    run sudo ln -sfn /usr/share/xsessions/i3.desktop /etc/ly/i3-session/i3.desktop
    if [ "$DRY_RUN" -eq 1 ]; then
        dry; printf 'set /etc/ly/config.ini: xsessions = /etc/ly/xsessions:/etc/ly/i3-session\n'
    else
        config=$(sed '/^[[:space:]]*xsessions[[:space:]]*=/d' /etc/ly/config.ini)
        write_file /etc/ly/config.ini "$config
xsessions = /etc/ly/xsessions:/etc/ly/i3-session" sudo
    fi
}

install_ly() {
    local zig_env="$SRC_DIR/zig-$ZIG_VERSION" ly_src="$SRC_DIR/ly" ly_stage="$SRC_DIR/ly-stage" f dm
    run mkdir -p "$SRC_DIR"
    if [ "$DO_PACKAGES" -eq 1 ]; then
        run sudo env DEBIAN_FRONTEND=noninteractive apt-get "${APT_OPTS[@]}" install -y --no-install-recommends "${APT_LY[@]}"
    fi
    if [ ! -x "$zig_env/bin/python" ] || ! "$zig_env/bin/python" -m ziglang version 2>/dev/null | grep -qx "$ZIG_VERSION"; then
        # ~90 MB: with --quiet it looked frozen on slow connections, so pip
        # shows its progress bar, and gives up after retries instead of hanging.
        info "Installing Zig $ZIG_VERSION (official build from PyPI, ~90 MB)"
        run rm -rf "$zig_env"
        run python3 -m venv "$zig_env"
        if ! net_retry "$zig_env/bin/pip" install --disable-pip-version-check --progress-bar on \
                --timeout 30 --retries 3 "ziglang==$ZIG_VERSION"; then
            warn "Could not download Zig; skipping ly (run install.sh again later, or use --no-ly)"
            return 0
        fi
    fi
    if [ ! -d "$ly_src/.git" ]; then
        info "Cloning ly $LY_VERSION"
        clone_once https://github.com/fairyglade/ly "$LY_VERSION" "$ly_src"
    fi
    run rm -rf "$ly_stage"
    info "Building ly $LY_VERSION (downloads its dependencies and compiles; it can take a few minutes)"
    if [ "$DRY_RUN" -eq 1 ]; then
        net_retry "$zig_env/bin/python" -m ziglang build installexe -Dinit_system=systemd -Ddest_directory="$ly_stage"
    else
        (cd "$ly_src" && net_retry "$zig_env/bin/python" -m ziglang build installexe \
            -Dinit_system=systemd -Ddest_directory="$ly_stage")
    fi
    info "Installing ly"
    atomic_install 755 "$ly_stage/usr/bin/ly" /usr/bin/ly sudo
    atomic_install 644 "$ly_stage/usr/lib/systemd/system/ly@.service" /usr/lib/systemd/system/ly@.service sudo
    run sudo install -d /etc/ly
    if [ "$DRY_RUN" -eq 1 ]; then
        run sudo cp -r "$ly_stage/etc/ly/lang" /etc/ly/
    else
        publish_dir "$ly_stage/etc/ly/lang" /etc/ly/lang sudo
    fi
    atomic_install 755 "$ly_stage/etc/ly/setup.sh" /etc/ly/setup.sh sudo
    atomic_install 644 "$ly_stage/etc/ly/config.ini.example" /etc/ly/config.ini.example sudo
    if [ ! -e /etc/ly/custom-sessions ]; then
        if [ "$DRY_RUN" -eq 1 ]; then
            run sudo cp -r "$ly_stage/etc/ly/custom-sessions" /etc/ly/
        else
            publish_dir "$ly_stage/etc/ly/custom-sessions" /etc/ly/custom-sessions sudo
        fi
    fi
    for f in ly ly-autologin; do
        [ -e "/etc/pam.d/$f" ] || atomic_install 644 "$ly_stage/etc/pam.d/$f" "/etc/pam.d/$f" sudo
    done
    if [ ! -e /etc/ly/config.ini ]; then
        # first install: ly in Spanish with Aylur's colors (blue border)
        if [ "$DRY_RUN" -eq 1 ]; then
            dry
            printf 'write /etc/ly/config.ini from %s (lang = es, Aylur colors)\n' "$ly_stage/etc/ly/config.ini"
        else
            write_file /etc/ly/config.ini "$(sed -e 's/^lang = .*/lang = es/' \
                -e 's/^border_fg = .*/border_fg = 0x0051A4E7/' \
                -e 's/^bg = .*/bg = 0x00171717/' \
                "$ly_stage/etc/ly/config.ini")" sudo
        fi
    fi
    configure_ly_sessions
    # Validate/enable the replacement before disabling a working login manager.
    run sudo systemctl daemon-reload
    run sudo systemctl enable "ly@tty$LY_TTY.service"
    run sudo systemctl set-default graphical.target
    # one login manager only: ly owns tty$LY_TTY
    for dm in lightdm gdm3 gdm sddm lxdm xdm; do
        if systemctl is-enabled --quiet "$dm.service" 2>/dev/null; then
            info "Disabling $dm (replaced by ly)"
            run sudo systemctl disable "$dm.service"
        fi
    done
    # Some DMs (gdm3) are only reachable through this alias, and it can be left
    # pointing at a removed unit: ly is enabled per tty, so drop it.
    if [ -L /etc/systemd/system/display-manager.service ]; then
        info "Removing $(readlink /etc/systemd/system/display-manager.service) as display manager"
        run sudo rm -f /etc/systemd/system/display-manager.service
    fi
    run sudo systemctl disable "getty@tty$LY_TTY.service" || true
}

# ------------------------------------------------------------ terminal
# Powerlevel10k en ~/.powerlevel10k, fijado a un tag. La config es
# profiles/common/shell/p10k.zsh (enlazada a ~/.p10k.zsh).
P10K_TAG="v1.20.0"
install_p10k() {
    local dir="$HOME/.powerlevel10k"
    if [ -r "$dir/powerlevel10k.zsh-theme" ]; then
        info "powerlevel10k already installed"
        return
    fi
    info "Installing powerlevel10k $P10K_TAG"
    clone_once https://github.com/romkatv/powerlevel10k.git "$P10K_TAG" "$dir"
}

# zsh como shell de login (Kali ya la trae; en Arch depende de la instalación).
set_login_shell() {
    local zsh cur
    zsh=$(command -v zsh) || { warn "zsh is not installed; keeping the current login shell"; return; }
    cur=$(getent passwd "$USER" | cut -d: -f7)
    if [ "$(basename "$cur")" = zsh ]; then
        info "Login shell is already zsh"
        return
    fi
    info "Setting the login shell to $zsh"
    run sudo usermod -s "$zsh" "$USER"
}

# Los handlers de terminal/apertura genérica pueden ser el fallback de xdg-mime,
# pero no son exploradores. Conserva cualquier otro explorador ya elegido.
default_file_manager() {
    # Existing VM installs may already have KWallet from Nautilus recommends.
    # Hide its launcher locally; do not uninstall packages the user may use.
    local desktop desktop_id
    while IFS= read -r -d '' desktop; do
        desktop_id=${desktop#/usr/share/applications/}
        desktop_id=${desktop_id//\//-}
        write_file "${XDG_DATA_HOME:-$HOME/.local/share}/applications/$desktop_id" "[Desktop Entry]
Type=Application
Name=KWalletManager
Hidden=true"
    done < <(find /usr/share/applications -type f -iname '*kwalletmanager*.desktop' -print0 2>/dev/null)
    have nautilus && have xdg-mime || return 0
    local cur
    cur=$(xdg-mime query default inode/directory 2>/dev/null)
    case "$cur" in
        org.gnome.Nautilus.desktop) info "Nautilus is already the default file manager"; return ;;
        ""|kitty*.desktop|*Alacritty*.desktop|*alacritty*.desktop|foot*.desktop|*wezterm*.desktop|*WezTerm*.desktop| \
        *terminal*.desktop|*Terminal*.desktop|*xterm*.desktop|*konsole*.desktop|exo-file-manager.desktop|xdg-open.desktop) ;;
        *) info "Keeping $cur as the default file manager"; return ;;
    esac
    info "Setting Nautilus as the default file manager"
    run xdg-mime default org.gnome.Nautilus.desktop inode/directory application/x-gnome-saved-search
}

# El paquete burpsuite de Kali solo trae el comando; el acceso directo viene en
# kali-menu, que no instalamos. Sin .desktop no sale en el launcher.
burp_desktop_entry() {
    local jar=/usr/share/burpsuite/burpsuite.jar f
    have burpsuite || return 0
    for f in /usr/share/applications/*.desktop "$HOME"/.local/share/applications/*.desktop; do
        [ -f "$f" ] && [ "$(basename "$f")" != burpsuite.desktop ] && grep -qi '^Exec=.*burpsuite' "$f" && return 0
    done
    local icon="$HOME/.local/share/icons/hicolor/64x64/apps/burpsuite.png"
    if [ -f "$jar" ] && [ ! -f "$icon" ] && have unzip; then
        run mkdir -p "$(dirname "$icon")"
        if [ "$DRY_RUN" -eq 0 ]; then
            local tmp
            tmp=$(mktemp "$WORK_DIR/burp.XXXXXX")
            if unzip -p "$jar" resources/Media/icon64community.png >"$tmp" 2>/dev/null; then
                atomic_install 644 "$tmp" "$icon"
            fi
            rm -f "$tmp"
        fi
    fi
    write_file "$HOME/.local/share/applications/burpsuite.desktop" "[Desktop Entry]
Type=Application
Name=Burp Suite
GenericName=Web proxy
Comment=Pentesting de aplicaciones web
Exec=burpsuite
Icon=$([ -f "$icon" ] && echo "$icon" || echo burpsuite)
Terminal=false
Categories=Development;Security;
StartupWMClass=burp-StartBurp"
}

# ------------------------------------------------------------ main
step_packages() {
    case "$DISTRO" in
        kali) install_apt ;;
        arch) install_pacman ;;
    esac
}

step_fonts() {
    if [ "$DISTRO" = kali ]; then
        install_fonts
    else
        # Arch: the Nerd Fonts come from pacman; Phosphor is only in the AUR.
        run mkdir -p "$FONT_DIR"
        optional install_phosphor
        run fc-cache -f "$FONT_DIR"
    fi
}

step_themes() {
    optional install_adw_gtk3
    optional install_kora_pgrey
}

START=$SECONDS
if [ "$UI" -eq 1 ]; then
    printf '\n  %snosfeik-dotfiles-bar%s %s· %s · %s%s%s\n\n' "$U_BOLD" "$U_OFF" "$U_DIM" "$PROFILE" "$DISTRO" \
        "$([ -n "$VIRT" ] && [ "$VIRT" != none ] && echo " · $VIRT")" "$U_OFF"
fi

if [ "$DO_PACKAGES" -eq 1 ]; then
    step "Paquetes ($([ "$DISTRO" = kali ] && echo apt || echo pacman))" step_packages
elif [ "$UI" -eq 1 ]; then
    printf '  %s· Paquetes (omitido)%s\n' "$U_DIM" "$U_OFF"
else
    info "Skipping packages (--no-packages)"
fi
if [ "$DISTRO" = kali ]; then step "Quitar dunst (las notificaciones son de la barra)" block_dunst; fi
if [ "$DISTRO" = kali ]; then step "Arranque rápido de kitty" kitty_bytecode; fi

step "Rust" setup_rust
step "Compilar la barra (aylur-shell)" install_shell
step "Selector de color (xcolor)" install_xcolor
if [ "$DO_FONTS" -eq 1 ]; then step "Fuentes" step_fonts; fi
if [ "$DO_THEMES" -eq 1 ]; then step "Tema GTK e íconos" step_themes; fi
if [ "$DO_TERMINAL" -eq 1 ]; then step "Powerlevel10k" optional install_p10k; fi

step "Configs (i3, picom, kitty, GTK)" link_configs
if have burpsuite; then step "Acceso directo de Burp" burp_desktop_entry; fi
if [ "$DO_NAUTILUS" -eq 1 ]; then step "Nautilus por defecto" default_file_manager; fi
if [ "$DO_TERMINAL" -eq 1 ]; then step "zsh como shell" set_login_shell; fi
step "Wallpapers" setup_wallpapers

case "$PROFILE" in
    vm) step "Herramientas de la VM" setup_vm_guest ;;
    laptop) step "GPU de la laptop" setup_laptop_gpu ;;
esac

if [ "$DISTRO" = kali ] && [ "$DO_LY" -eq 1 ]; then
    step "ly (pantalla de login)" optional install_ly
else
    step "Sesión i3 en el login" check_display_manager
fi

if [ "$DISTRO" = arch ] && ! systemctl is-active --quiet NetworkManager.service 2>/dev/null; then
    warn "NetworkManager is not running: the bar's network menu needs it (sudo systemctl enable --now NetworkManager)"
fi

if [ "$UI" -eq 1 ]; then
    printf '\n  %sListo%s en %s %s· log: %s%s\n' "$U_GREEN" "$U_OFF" "$(fmt_secs $((SECONDS - START)))" "$U_DIM" "$LOG_DIR/install.log" "$U_OFF"
elif [ "$DRY_RUN" -eq 1 ]; then info "Done (dry run: nothing was changed)."; else info "Done."; fi
[ -d "$BACKUP_DIR" ] && info "Los archivos reemplazados quedaron respaldados en $BACKUP_DIR"
cat <<EOF

Siguientes pasos
EOF
if [ "$DISTRO" = arch ]; then
    printf '  1. Cierra sesión y vuelve a entrar (o reinicia) para activar el audio de PipeWire. En una instalación limpia, se recomienda reiniciar.\n'
    printf '     Si tienes gestor de login, elige "i3"; desde una tty, ejecuta startx.\n'
else
    printf '  1. Cierra sesión (o reinicia) y entra a la sesión "i3" en la pantalla de login.\n'
fi
cat <<EOF
  2. Posición de la barra: Super+Shift+B la cambia (izquierda o arriba).
  3. Wallpapers: pon imágenes en $CONFIG_DIR/wallpapers y elige una con Super+coma.
  4. Consumo de memoria: ps -o rss,cmd -C aylur-shell
EOF
