#!/usr/bin/env python3
"""Generate the i3-only grey versions of the shell colors from the originals.

Dark: every blue/cyan/violet colour (hue 170-290°, saturation > 0.15) becomes a
grey with the same relative luminance, so contrast on the dark background stays
the same; reds, greens and yellows are kept.
Light: the dark result with every light colour mirrored in lightness, so it
reads on the white background of the bar's light mode.

Outputs mono-dark.zsh, mono-light.zsh, lsd/colors-dark.yaml, lsd/colors-light.yaml.
mono.zsh (hand-written) loads the one matching the current mode.
Run again if ~/.zshrc, ~/.p10k.zsh or lsd's colors change.
"""
import colorsys, os, re

HOME = os.path.expanduser("~")
OUT = os.path.dirname(os.path.abspath(__file__))
STATE = os.environ.get("XDG_STATE_HOME", f"{HOME}/.local/state") + "/theme-mono"

def lum(r, g, b):
    f = lambda c: (c / 255) / 12.92 if c <= 10 else (((c / 255) + 0.055) / 1.055) ** 2.4
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)

def grey(r, g, b):
    h, l, s = colorsys.rgb_to_hls(r / 255, g / 255, b / 255)
    if s <= 0.15 or not (170 <= h * 360 <= 290):
        return r, g, b
    y = lum(r, g, b)
    v = 12.92 * y if y <= 0.0031308 else 1.055 * y ** (1 / 2.4) - 0.055
    v = round(v * 255)
    return v, v, v

def light(r, g, b):
    r, g, b = grey(r, g, b)
    h, l, s = colorsys.rgb_to_hls(r / 255, g / 255, b / 255)
    if l > 0.4:
        l = min(1 - l, 0.42)
    return tuple(round(c * 255) for c in colorsys.hls_to_rgb(h, l, s))

def variant(fn):
    def hexsub(m):
        r, g, b = (int(m.group(1)[i:i + 2], 16) for i in (0, 2, 4))
        return "#%02x%02x%02x" % fn(r, g, b)
    def rgbsub(m):
        return "%d;%d;%d" % fn(*(int(x) for x in m.groups()))
    return hexsub, rgbsub

def original(path, saved):
    """The user's file, or the copy theme-mono saved if ours is in place."""
    text = open(path).read()
    if "theme-mono" in text.splitlines()[0] and os.path.exists(saved):
        text = open(saved).read()
    return text

zshrc = open(f"{HOME}/.zshrc").read()
p10k = open(f"{HOME}/.p10k.zsh").read()
lsd = original(f"{HOME}/.config/lsd/colors.yaml", f"{STATE}/lsd_colors.yaml")

for mode, fn in (("dark", grey), ("light", light)):
    hexsub, rgbsub = variant(fn)
    lines = [f"# Generado por gen-mono.py ({mode}); lo carga mono.zsh."]
    m = re.search(r"^export LS_COLORS='([^']*)'", zshrc, re.M)
    if m:
        lines.append("export LS_COLORS='%s'" % re.sub(
            r"38;2;(\d+);(\d+);(\d+)", lambda m: "38;2;" + rgbsub(m), m.group(1)))
    for m in re.finditer(r"^(ZSH_HIGHLIGHT_STYLES\[[^]]+\]=.*)$", zshrc, re.M):
        lines.append(re.sub(r"#([0-9a-fA-F]{6})", hexsub, m.group(1)))
    for m in re.finditer(r"^\s*typeset -g (POWERLEVEL9K_[\w{},]+)='?(#[0-9a-fA-F]{6})'?\s*$", p10k, re.M):
        new = re.sub(r"#([0-9a-fA-F]{6})", hexsub, m.group(2))
        if new != m.group(2):
            lines.append(f"typeset -g {m.group(1)}='{new}'")
    # my_git_formatter keeps its colours in locals: patch the original body
    # (saved by mono.zsh in $_mono_gitfmt before the first patch).
    pairs = sorted({(h.lower(), hexsub(re.match(r"#(.{6})", h))) for h in re.findall(r"#[0-9a-fA-F]{6}", p10k)})
    pairs = [(o, n) for o, n in pairs if o != n]
    lines += ["if [[ -n $_mono_gitfmt ]]; then", "  local _f=$_mono_gitfmt"]
    lines += [f"  _f=${{_f//'{o}'/'{n}'}}" for o, n in pairs]
    lines += ["  functions[my_git_formatter]=$_f", "fi", ""]
    open(f"{OUT}/mono-{mode}.zsh", "w").write("\n".join(lines))
    out = re.sub(r"\[(\d+), (\d+), (\d+)\]", lambda m: "[%d, %d, %d]" % fn(*(int(x) for x in m.groups())), lsd)
    out = re.sub(r"^# Nosfeik —", f"# Grises {mode} (gen-mono.py) —", out, count=1, flags=re.M)
    open(f"{OUT}/lsd/colors-{mode}.yaml", "w").write(out)
    print(mode, len(lines), "lines")
