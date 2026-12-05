# Perfiles

`i3/config` es la base que comparten todas las máquinas. Lo que cambia entre máquinas
(binds, reglas, autostart, picom, DPI) va en un perfil, que i3 carga con el
`include ~/.config/i3-local/*.conf` del final de la base.

- `vm/`: VirtualBox o VMware, sin picom. Bajo Xorg de ~318 ms a ~3 ms por apertura/cierre de popup; conservo los binds de Aylur y el inicio de la VM.
- `laptop/`: ROG Zephyrus G16 GA605KP con Arch. Los binds y reglas de mi Hyprland/Ambxst.
- `common/`: lo que usan los dos: `theme-mono` y los colores de la barra en kitty, zsh, lsd, GTK
  e iconos (ver "Colores en i3" en el README principal).

## Qué va dónde

| Archivo del repo | Destino | Notas |
|---|---|---|
| `i3/config` | `~/.config/i3/config` | igual en las dos (hoy `~/.config/i3` es symlink al `i3/` del repo) |
| `profiles/<perfil>/i3.conf` | `~/.config/i3-local/profile.conf` (symlink) | **quitar** `~/.config/i3-local/laptop.conf` en la laptop, si no los binds salen duplicados |
| `profiles/<perfil>/bin/` | `~/.config/i3-local/bin` (symlink) | los configs llaman `~/.config/i3-local/bin/...` |
| `profiles/laptop/picom.conf` | `~/.config/picom/picom.conf` | solo laptop; hoy está en `~/.config/picom-laptop/picom.conf` |
| `profiles/<perfil>/Xresources` | `~/.Xresources` | se tiene que cargar **antes** de i3 (i3 escala los gaps con `Xft.dpi` al arrancar); ly/xinit lo cargan y los perfiles hacen `xrdb -merge` otra vez |
| `profiles/<perfil>/xsettingsd.conf` | `~/.config/xsettingsd/xsettingsd.conf` | plantilla de `theme-mono` (DPI, cursor, fuentes del perfil) |
| `profiles/common/bin/theme-mono` | `~/.config/i3-local/theme-mono` | colores de la barra en los dos perfiles; las llamadas directas se envían a la barra si está activa |
| `profiles/common/bin/on-theme` | `~/.config/aylur-shell/on-theme` | hook que ejecuta `theme-mono` con `NOSFEIK_THEME_HOOK=1`, sin volver a enviar el cambio a la barra |
| `~/.xinitrc` (generado) | inicio con `startx` | carga `~/.xprofile`, `~/.Xresources` y los hooks de xinit antes de i3; los gestores de login leen `.xprofile` por su cuenta |
| `profiles/common/{kitty,shell}` | `~/.config/i3-local/{kitty,shell}` | kitty (`.xprofile`) y zsh (`.zshrc`) |
| `profiles/common/themes/*` | `~/.local/share/themes/` | `nosfeik-dark` y `nosfeik-light` (GTK3 y GTK4 sin libadwaita) |
| `profiles/common/icons/nosfeik-grey/index.theme` | `~/.local/share/icons/nosfeik-grey/` | carpeta real; `places/` enlazado a kora-pgrey |

`install.sh --vm` o `install.sh --laptop` hace todos estos enlaces (y respalda lo que reemplaza
en `~/.local/state/nosfeik-dotfiles-bar-backup-<fecha>/`); ver el README principal.

En la VM, `vbox-autofit` antes vivía en `~/.local/bin`; ahora el perfil lo llama desde
`~/.config/i3-local/bin`.

## GTK4 y kitty en las VMs

`session-exec` aplica `vm/bin/session-env` a los lanzamientos de la barra, terminal
y accesos directos del perfil. Se ejecuta **después** del inicio de IM del display
manager: no exportamos `GTK_IM_MODULE` en `.xprofile`, porque eso puede impedir
que `im-config` configure/inicie el IM. En la laptop no cambia el entorno.
En cualquier VM (VirtualBox y VMware), sin un daemon IM del usuario
(IBus, Fcitx, UIM, SCIM, Nimf, HIME o gcin), selecciona `GTK_IM_MODULE=simple`:
en VirtualBox Nautilus y pavucontrol no llegaban a abrir y en VMware truenan con
segfault (Kali trae `ibus-gtk4` sin `ibus-daemon` y apt actualiza GTK y glib).
Si el daemon está activo, conserva la selección y los módulos del usuario.
No modifica `~/.xinputrc`, `/etc/environment`, Qt ni `XMODIFIERS`.

La evidencia B-30/B-31 aísla el problema al contexto de entrada de GTK4: cambiar
solo `GTK_IM_MODULE=simple` permite que Nautilus y pavucontrol mapeen. No contiene
el valor original de la variable, los paquetes IM ni los procesos del guest;
por eso no demuestra que falte `ibus-gtk4` ni identifica el archivo que lo impuso.
La fuente probable es la configuración IM heredada de Kali: `im-config` lee
`~/.xinputrc` (o autodetecta) desde `70im-config_launch`; GTK también puede tomar
`Gtk/IMModule` de XSETTINGS si la variable está vacía.
Fuentes: [im-config](https://browse.dgit.debian.org/im-config.git/tree/70im-config_launch)
y [GTK4](https://docs.gtk.org/gtk4/running.html#gtk_im_module).
Para precisar el origen en el guest, antes de aplicar el fallback, comprobar
`env | grep -E 'IM_MODULE|XMODIFIERS'`, `pgrep -a -u "$(id -u)" -f 'ibus|fcitx'`,
`im-config -m`, `~/.xinputrc`, `/etc/environment`, `/etc/default/im-config` y
`dpkg -l 'ibus*' 'im-config'`. Un módulo GTK3 instalado no prueba que exista el de GTK4.

Kitty usa `vm/bin/kitty`, que exporta `LIBGL_ALWAYS_SOFTWARE=1` antes de ejecutar
`/usr/bin/kitty`, únicamente en VirtualBox. `session-exec` lo coloca en PATH para
i3 y la barra (incluidos `.desktop` con `Terminal=true`). El instalador además
crea overrides locales de `kitty.desktop` y `kitty-open.desktop` en VirtualBox,
conservando argumentos, acciones y MIME del paquete: cubren incluso Exec absolutos.
Al reinstalar con otro hipervisor o perfil retira solo sus overrides marcados.
En VM quito picom; no cambio `cursor_trail`: B-41 sigue roto, B-42 con
software se ve limpio. VMware también anuncia SVGA3D; se detecta el hipervisor,
no el nombre del renderer. Cerrar sesión y volver a entrar después de instalar.

Prueba sin servidor gráfico: `bash tests/vm-graphics.sh`. La validación visual
pendiente en el guest es repetir B-30/B-40 desde Super+Return y el launcher,
y comprobar un inicio con IBus activo para verificar el método de entrada.

Paquetes extra de la laptop: `xss-lock xsettingsd i3lock xorg-xinput xorg-xset asusctl
brightnessctl python`.

Para validar un perfil sin tocar la sesión:

```bash
grep -v '^include ' i3/config > /tmp/i3-test
cat profiles/laptop/i3.conf >> /tmp/i3-test
i3 -C -c /tmp/i3-test
picom --config profiles/laptop/picom.conf --diagnostics
```

## Binds de la laptop

Fuente: `binds.lua` (Hyprland) o `binds.json` (Ambxst). "base" = está en `i3/config` porque es
igual en los dos perfiles.

| Tecla | Acción en i3 | Fuente |
|---|---|---|
| Super+Return / tecla Copilot | kitty | binds.lua (base / laptop) |
| Super+E | nautilus | binds.lua |
| Super+G | brave-origin-nightly | Ambxst |
| Super+H | firefox | Ambxst |
| Super+Shift+O | `~/.local/bin/win11` (RDP) | binds.lua |
| Super+D | `aylur-shell toggle app_launcher` | Ambxst launcher (base) |
| Super+V | `aylur-shell toggle clipboard` | Ambxst clipboard (base) |
| Super+Coma | `aylur-shell toggle wallpapers` | Ambxst wallpapers (base) |
| Super+A | `aylur-shell toggle quicksettings` | Ambxst dashboard |
| Super+Shift+Q | `aylur-shell toggle powermenu` | Ambxst powermenu |
| Super+L | `lock` (i3lock) | Ambxst lockscreen |
| Super+S, Super+Shift+S, Fn+F6 | `i3/scripts/take_edit_copy.sh region` | Ambxst screenshot / binds.lua |
| Super+Shift+B | `aylur-shell bar toggle` (izquierda/arriba) | Ambxst bar (base) |
| Super+Ctrl+Alt+B | reiniciar aylur-shell | Ambxst quit |
| Super+Shift+R | reload de i3 + gaps de la barra | Ambxst reload (base) |
| Super+Espacio | siguiente layout de teclado | input.lua `grp:win_space_toggle` (base) |
| Super+Q | cerrar ventana | binds.lua (base) |
| Super+T | flotante on/off | binds.lua |
| Super+F | pantalla completa | binds.lua |
| Super+Shift+F | `layout toggle tabbed split` (≈ maximizar) | Ambxst maximize |
| Super+flechas, Super+Ctrl+H/J/K/L, Super+Ctrl+Z/X | foco | binds.lua / Ambxst |
| Super+Shift+flechas / H/J/K/L | mover ventana | Ambxst |
| Super+Ctrl+Alt+←/H, →/L | mover ventana (swap-column) | Ambxst |
| Super+Alt+←/H, →/L | ancho ±10 % | Ambxst resize-column |
| Super+Alt+↑/K, ↓/J | alto ∓50 px | binds.lua |
| Super+Shift+N | modo resize | nuevo (i3) |
| Super+1…0 | `aylur-shell workspace N` (1-10) | binds.lua (1-5 en base) |
| Super+Shift+1…0 | `aylur-shell workspace N --move`: mover ventana y seguirla | binds.lua |
| Super+Alt+1…0, Super+Ctrl+Alt+1…0 | `aylur-shell workspace N --send`: mover ventana sin seguirla | Ambxst |
| Super+rueda, Super+Shift+Z/X | `aylur-shell workspace prev_on_output/next_on_output`: workspace ocupado anterior/siguiente | Ambxst |
| Super+Z/X | `aylur-shell workspace prev/next`: anterior/siguiente por número (1-10) | Ambxst |
| Super+Shift+V / Super+Alt+V | scratchpad: enseñar / mandar ventana | Ambxst special workspace |
| Super+botón izq./der. | mover / redimensionar flotante (`floating_modifier`) | binds.lua (base) |
| Volumen, mic, mute, media | `aylur-shell volume/player` (5 %, tope 100 %, OSD) | binds.lua (base) |
| XF86AudioMedia | play/pause | Ambxst |
| XF86Calculator | gnome-calculator | Ambxst |
| Fn+F7/F8 | brillo `brightnessctl -e4 -n2` + notificación | binds.lua |
| Tecla ROG (M4) | `aylur-shell toggle rog` | binds.lua |
| Fn+F4 (Aura) | `kbd-light`: brillo del teclado off/low/med/high | binds.lua (antes efecto Aura) |
| Fn+F5 | `rog-profile`: solo notifica, el kernel ya cambia el perfil | binds.lua |
| Fn+F10 | `touchpad-toggle` | binds.lua |
| Print / Shift+Print | captura región / pantalla (maim) | Aylur (base) |

Conflictos con Aylur resueltos a favor de Hyprland en la laptop (los de Aylur siguen en
`vm/i3.conf`): Super+G, E, F, Shift+F, T, H, L, J, K, ←/→, Shift+←/→, Shift+1-5, Ctrl+H/J/K/L,
Alt+H/J/K/L, Shift+S. En la laptop no están Ctrl+Shift+R (recargar sin caché en el navegador) ni
Alt+Q.

Sin port: assistant, emoji, notes, lens, tmux, config, overview, screenrecord y pentest toggle
de Ambxst (aylur-shell no tiene esas vistas), fake fullscreen, promote/toggle-fit/full-column
(layout scrolling de Hyprland), gestos de 3 dedos (se hacen en la barra) y la tapa
(`lid-power.sh` usa `ambxst`; en X11 la tapa la maneja logind).
