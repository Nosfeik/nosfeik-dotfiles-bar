#!/usr/bin/env python3
"""Render GTK4 notebooks and libadwaita windows in both modes.

Requires python-gobject, GTK4 >= 4.20, libadwaita and Pillow. Optional Xvfb:
  GSK_RENDERER=cairo xvfb-run -a -s '-screen 0 800x600x24 -extension GLX' python3 tests/gtk4-theme.py
The notebook's blank stack reproduces pavucontrol's formerly white background.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def probe(kind, mode, prefer_dark, target):
    import gi
    gi.require_version('Gtk', '4.0')
    from gi.repository import Gtk, GLib, Gdk
    from PIL import Image

    Gtk.init()
    settings = Gtk.Settings.get_default()
    settings.set_property('gtk-application-prefer-dark-theme', prefer_dark == 'True')
    # Remove CSS transitions: after-paint then represents the final style,
    # rather than an intermediate animation frame.
    settings.set_property('gtk-enable-animations', False)
    if kind == 'adw':
        gi.require_version('Adw', '1')
        from gi.repository import Adw
        Adw.init()
        Adw.StyleManager.get_default().set_color_scheme(
            Adw.ColorScheme.FORCE_DARK if mode == 'dark' else Adw.ColorScheme.FORCE_LIGHT)
        window = Adw.Window()
    else:
        settings.set_property('gtk-theme-name', f'nosfeik-{mode}')
        window = Gtk.Window()
    window.set_decorated(False)
    window.set_default_size(600, 400)
    label = Gtk.Label(label='Texto legible')
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    box.append(label)
    box.append(Gtk.Button(label='Botón'))
    if kind == 'gtk':
        notebook = Gtk.Notebook()
        notebook.append_page(box, Gtk.Label(label='Playback'))
        window.set_child(notebook)
    else:
        window.set_content(box)
    # Observe each initial palette and both live transitions in the same window.
    # Capture GTK's own render node, not a fixed pixel on the desktop: a tiling
    # WM can put the window anywhere, with another app at (300, 250).
    modes = [mode, 'light' if mode == 'dark' else 'dark', mode]
    window.present()
    clock = window.get_frame_clock()
    loop = GLib.MainLoop()
    results = []
    errors = []
    pending = True

    def switch():
        nonlocal pending
        pending = True
        next_mode = modes[len(results)]
        if kind == 'gtk':
            settings.set_property('gtk-theme-name', f'nosfeik-{next_mode}')
        else:
            Adw.StyleManager.get_default().set_color_scheme(
                Adw.ColorScheme.FORCE_DARK if next_mode == 'dark' else Adw.ColorScheme.FORCE_LIGHT)
        window.queue_draw()
        clock.request_phase(Gdk.FrameClockPhase.AFTER_PAINT)
        return GLib.SOURCE_REMOVE

    def capture(_clock):
        nonlocal pending
        if not pending:
            return
        try:
            width, height = window.get_width(), window.get_height()
            paintable = Gtk.WidgetPaintable.new(window)
            snapshot = Gtk.Snapshot.new()
            paintable.snapshot(snapshot, width, height)
            node = snapshot.to_node()
            if node is None:
                # Mapping/configure events can precede the first widget snapshot.
                # Request a paint, keeping this stage pending until it exists.
                window.queue_draw()
                clock.request_phase(Gdk.FrameClockPhase.AFTER_PAINT)
                return
            pending = False
            texture = window.get_renderer().render_texture(node, None)
            assert texture.save_to_png(target), 'Could not save rendered window'
            with Image.open(target) as rendered:
                background = rendered.convert('RGB').getpixel((width // 2, height * 3 // 4))
            foreground = label.get_color()
            results.append(dict(mode=modes[len(results)],
                                phase='initial' if not results else f'live switch {modes[len(results) - 1]} -> {modes[len(results)]}',
                                background=background,
                                foreground=[foreground.red, foreground.green, foreground.blue]))
            if len(results) == len(modes):
                loop.quit()
            else:
                # Change settings outside the current paint cycle. The next
                # after-paint runs after GTK has restyled, laid out and drawn.
                GLib.idle_add(switch)
        except Exception as error:
            errors.append(error)
            loop.quit()

    clock.connect('after-paint', capture)
    loop.run()
    window.destroy()
    if errors:
        raise errors[0]
    print(json.dumps(results))


def luminance(rgb):
    linear = [v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4 for v in rgb]
    return sum(a * b for a, b in zip(linear, [.2126, .7152, .0722]))


def main():
    repo = Path(__file__).resolve().parent.parent
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        config = root / 'config/gtk-4.0'
        data = root / 'data/themes'
        config.mkdir(parents=True)
        data.mkdir(parents=True)
        shutil.copy(repo / 'profiles/common/gtk/gtk4.css', config / 'gtk.css')
        for mode in ('light', 'dark'):
            (data / f'nosfeik-{mode}').symlink_to(repo / f'profiles/common/themes/nosfeik-{mode}')
        # GL avoids Cairo's XShm presentation path when the host X server and
        # test run in different IPC namespaces. Allow Cairo for headless Xvfb.
        env = dict(os.environ, XDG_CONFIG_HOME=str(root / 'config'), XDG_DATA_HOME=str(root / 'data'),
                   GSK_RENDERER=os.environ.get('GSK_RENDERER', 'gl'),
                   GTK_A11Y='none', GSETTINGS_BACKEND='memory')
        env.pop('GTK_THEME', None)
        for kind in ('gtk', 'adw'):
            for mode in ('dark', 'light'):
                for prefer_dark in (False, True):
                    output = subprocess.run([sys.executable, __file__, kind, mode, str(prefer_dark),
                                             str(root / 'render.png')], env=env, text=True,
                                            capture_output=True, timeout=10)
                    assert output.returncode == 0, output.stderr
                    assert 'Theme parser' not in output.stderr, output.stderr
                    results = json.loads(output.stdout)
                    assert len(results) == 3, results
                    for colors in results:
                        bg = luminance([v / 255 for v in colors['background']])
                        fg = luminance(colors['foreground'])
                        contrast = (max(bg, fg) + .05) / (min(bg, fg) + .05)
                        context = (kind, prefer_dark, colors)
                        assert (bg < .15 if colors['mode'] == 'dark' else bg > .75), context
                        assert contrast >= 4.5, (context, contrast)
                        print(f"{kind} {colors['mode']} (prefer-dark={prefer_dark}, "
                              f"{colors['phase']}): contrast {contrast:.1f}:1")


if __name__ == '__main__':
    if len(sys.argv) > 1:
        probe(*sys.argv[1:])
    else:
        main()
