# Detalles

Port de la barra de la rama [`eww` de Aylur/dotfiles](https://github.com/Aylur/dotfiles/tree/eww)
(Hyprland) a **i3 sobre X11**. Empezó con eww + un daemon en Rust; ahora todo es un solo binario,
**aylur-shell**, que dibuja la barra y los popups directo sobre X11 con el mismo look que el SCSS
de Aylur. Hay dos perfiles: `vm` (Kali en VirtualBox, host débil) y `laptop` (Arch en una ROG
Zephyrus G16 GA605KP, 2560x1600 a 240 Hz, Radeon 860M + RTX 5070).

| Ruta | Contenido |
|---|---|
| `shell/` | aylur-shell (Rust): barra, popups, notificaciones, OSD y servicios. Ver `shell/ARCHITECTURE.md`. |
| `eww/assets/` | Iconos del power menu, avatar y fondos de Aylur. aylur-shell los lee de `~/.config/eww/assets` (`AYLUR_SHELL_ASSETS` para cambiarlo). |
| `i3/` | `config` base (traducción de `hyprland.conf`) y `scripts/`. |
| `profiles/` | Lo que cambia por máquina: binds, autostart, picom, Xresources. Ver `profiles/README.md`. |
| `install.sh` | Instalador idempotente para Kali y Arch, con perfiles. |
| `bootstrap.sh` | Comando de una línea: instala git, clona el repo y ejecuta `install.sh`. |

## Instalación

```bash
git clone https://github.com/Nosfeik/nosfeik-dotfiles-bar ~/nosfeik-dotfiles-bar
cd ~/nosfeik-dotfiles-bar
./install.sh --vm --kali       # o --laptop --arch; como usuario normal, pide sudo cuando hace falta
```

Desde una Kali instalada **sin escritorio** (en *Software selection* desmarca todos los
escritorios), en la consola:

```bash
curl -fsSL https://raw.githubusercontent.com/Nosfeik/nosfeik-dotfiles-bar/main/bootstrap.sh | bash -s -- --vm
```

Después reinicia: en Kali aparece **ly**, elige la sesión `i3` (flechas izquierda/derecha) y entra.

### Opciones

| Flag | Qué hace |
|---|---|
| `--vm` / `--laptop` | Perfil. Si no se pasa, lo pregunta (solo con terminal; si no, falla). |
| `--kali` / `--arch` | Distro. Si no se pasa, sale de `/etc/os-release`. |
| `--no-packages` | No toca apt/pacman (`--no-apt` sigue funcionando). |
| `--no-ly` | Kali: no instala ly y deja el gestor de sesión que haya. |
| `--dry-run` | Imprime cada acción sin hacer nada. |

Se puede volver a ejecutar sin romper nada (por ejemplo tras un `git pull`): recompila, reinstala
el binario si cambió y vuelve a enlazar. Todo lo que reemplaza se mueve a
`~/.local/state/nosfeik-dotfiles-bar-backup-<fecha>/` con la misma ruta relativa a `$HOME`.

### Qué hace `install.sh`

1. **Paquetes**
   - Kali (`apt`): Xorg mínimo, i3, i3lock, kitty (picom solo en laptop), feh, maim, xclip, xdotool, ImageMagick,
     PipeWire con `pipewire-pulse`, NetworkManager, temas de iconos y dependencias de compilación.
     No usa `kali-desktop-i3` porque arrastra LightDM. Instala y bloquea `dunst` (apt 3 mete un
     escritorio entero para cumplir la recomendación de `libnotify4` si nada da un
     `notification-daemon`). Firefox ESR solo si no hay navegador.
   - Arch (`pacman -S --needed`, sin `-Syu`): lo mismo con nombres de Arch, más `xcolor`,
     `polkit-gnome` y las Nerd Fonts empaquetadas (`ttf-ubuntu-nerd`, `ttf-mononoki-nerd`,
     `ttf-jetbrains-mono-nerd`, `ttf-hack-nerd`). `rust` solo si no hay `cargo` ni `rustup`.
   - Laptop: `xss-lock xsettingsd brightnessctl asusctl python` (en Kali no existe `asusctl`, avisa).
2. **Rust**: en Kali con rustup (el de apt se queda atrás); en Arch el de pacman o rustup si ya está.
3. **aylur-shell**: `cargo build --release --locked` en `shell/` y lo instala en
   `/usr/local/bin` (con rename, así no hay que matar el que está corriendo). Borra `eww` y
   `bar-daemon` de instalaciones viejas.
4. **xcolor**: en Arch de pacman; en Kali `cargo install xcolor`.
5. **Fuentes** (Kali): Ubuntu, Mononoki y Hack Nerd Font v3.5.1 en `~/.local/share/fonts`.
6. **Symlinks**:

   | Destino | Origen |
   |---|---|
   | `~/.config/i3` | `i3/` |
   | `~/.config/eww` | `eww/` (solo quedan los assets) |
   | `~/.config/i3-local/profile.conf` | `profiles/<perfil>/i3.conf` |
   | `~/.config/i3-local/bin` | `profiles/<perfil>/bin/` |
   | `~/.config/picom/picom.conf` | `profiles/laptop/picom.conf` (solo laptop) |
   | `~/.Xresources` | `profiles/<perfil>/Xresources` |
   | `~/.config/xsettingsd/xsettingsd.conf` | `profiles/laptop/xsettingsd.conf` (solo laptop) |

   Si en `~/.config/i3-local/` hay un `laptop.conf` o `vm.conf` de antes de los perfiles, lo respalda
   (si no, los binds salen duplicados). En laptop, si `~/.config/picom` era symlink a la carpeta `picom/` vieja,
   lo cambia por una carpeta normal.
7. **Wallpapers**: si `~/.config/wallpapers/` está vacía copia los 7 fondos de Aylur; si no existe
   `~/.config/wallpaper` lo crea como symlink a uno. Genera `eww/assets/wallpaper.png` (miniatura de
   640 px para el buscador del launcher).
8. **Perfil vm**: en VirtualBox revisa que esté `VBoxClient-all` (Kali: `virtualbox-guest-x11`,
   Arch: `virtualbox-guest-utils` + `vboxservice`); el ajuste de tamaño lo hace
   `~/.config/i3-local/bin/vbox-autofit`, que arranca el perfil. En VMware instala `open-vm-tools`
   y escribe `~/.config/i3-local/vmware.conf` con `vmware-user-suid-wrapper` (resize y portapapeles).
9. **Perfil laptop**: si hay iGPU AMD **y** dGPU NVIDIA, instala `gpu-primary-guard`
   (`profiles/laptop/system/`), un servicio que corre en cada arranque antes del display manager.
   Si el panel interno está conectado a la AMD (MUX híbrido, `gpu_mux_mode=1`) escribe
   `/etc/X11/xorg.conf.d/20-amd-primary.conf`; si está en la NVIDIA (MUX dGPU) lo borra, porque
   dejaría la pantalla en negro. Así cambiar el MUX nunca rompe el login. El archivo usa una `ServerLayout`
   explícita con la NVIDIA en el driver `nvidia` como GPU de offload: con solo un `OutputClass`, `modesetting`
   tomaba la RTX y Xorg moría. También instala `80-nvidia-pm.rules` (runtime PM). Con nvidia-open 620 el
   driver reporta el D3 como no soportado en esta laptop, así que la RTX no se apaga del todo: en reposo queda
   en P8 (~3.6 W) en vez de P2 (~12 W) cuando dibujaba el escritorio. Pregunta antes si hay terminal.
10. **Login**
    - Kali: compila e instala **ly** `v1.3.2` (no está empaquetado) con Zig `0.15.1` de PyPI, en un
      venv dentro de `~/.local/share/aylur-i3/src`. La primera vez crea `/etc/ly/config.ini` en
      español con los colores de Aylur. Desactiva LightDM/GDM/SDDM/LXDM/XDM y `getty@tty2`, activa
      `ly@tty2`. Con `--no-ly` no toca nada de esto.
    - Arch: **no instala ly**. Deja el display manager que ya esté (la laptop usa GDM) y solo se
      asegura de que exista `/usr/share/xsessions/i3.desktop`.

### Posición de la barra

En `~/.config/i3/config`:

```
set $bar_position left   # left (barra vertical de Aylur) | top (su "topbar")
```

`Super+Shift+B` cambia entre izquierda y arriba al momento. La elección se recuerda en
`~/.cache/bar-daemon/bar-position` (la ruta se quedó del daemon viejo), así que `$bar_position` solo
es la posición inicial: borra ese fichero para volver a usarla.

### Tema de la barra

Oscuro es el valor inicial. El toggle «Modo oscuro» de quicksettings y
`aylur-shell theme <dark|light|toggle>` cambian la barra y todas las ventanas abiertas
al momento. La elección se guarda en `$XDG_CACHE_HOME/bar-daemon/theme`
(`~/.cache/bar-daemon/theme` por defecto) y se restaura al iniciar. No cambia el tema de
otras aplicaciones. Para asignar una tecla en tu configuración local de i3:

```i3
bindsym $mod+Shift+t exec --no-startup-id aylur-shell theme toggle
```

El claro usa la paleta GNOME de Aylur: fondo blanco, texto `#1f1f1f` y acentos
para controles. Los acentos y textos atenuados usan variantes oscuras al dibujarse
como texto para mantener contraste legible.

## Cómo probar

Tras iniciar sesión en i3 (perfil vm; los binds de la laptop están en `profiles/README.md`):

| Qué | Cómo |
|---|---|
| Workspaces 1–10 | `Super+1..0`; clic en los fantasmas 󰊠 de la barra; en la laptop, 3 dedos en horizontal (workspace adyacente) |
| Reloj y popup | clic en la hora → calendario + CPU/RAM/disco + uptime |
| Notificaciones | `notify-send "Hola" "cuerpo" -A ok=Abrir` → popup arriba; clic en la campana → centro de notificaciones |
| Volumen | teclas multimedia o `aylur-shell volume up` → OSD |
| Launcher | `Super+D` o el avatar de la barra; escribir filtra, flechas/Tab mueven la selección, `Enter` abre la seleccionada |
| Wallpapers | `Super+,` → cuadrícula con `~/.config/wallpapers`; clic o flechas + `Enter` para aplicar |
| Portapapeles | copia algo y `Super+V` → buscar, `Enter` copia el primero, fijar o borrar |
| Resolución | `Super+Shift+D` o el icono de monitor → elegir modo |
| Teclado | `Super+Espacio` cambia de distribución; Bloq Mayús muestra un aviso breve |
| Media | cualquier reproductor MPRIS aparece bajo el reloj |
| Power menu | icono rojo inferior |
| Color picker | icono del cuentagotas → `xcolor`, el color queda en el portapapeles |
| Capturas | `Print` (región) / `Shift+Print` (pantalla) → `~/Pictures/Screenshots`, con marca de agua, + portapapeles (`i3/scripts/take_edit_copy.sh`) |
| Bandeja del sistema | flecha `›` en la barra → popup con los iconos StatusNotifierItem; clic activa, clic derecho abre el menú |
| Batería | icono en la barra y anillo en el calendario (solo si existe `/sys/class/power_supply/*` de tipo Battery) |
| Tema claro/oscuro | campana → toggle «Modo oscuro» (encendido = oscuro), o `aylur-shell theme dark`, `light`, `toggle` desde terminal o un bind de i3 |
| Clima | tarjeta al final del calendario con Ciudad de México: temperatura, sensación térmica y estado; clic en el icono la actualiza (ver [Clima](#clima)) |
| Reiniciar la barra | `Ctrl+Shift+R` (vm) / `Super+Ctrl+Alt+B` (laptop) |

Desde terminal:

```bash
aylur-shell --help             # comandos y topics
aylur-shell dump sys           # último valor JSON de un topic
aylur-shell toggle quicksettings
ps -o rss,cmd -C aylur-shell   # memoria
```

El log está en `/tmp/aylur-shell.log` (lo redirige el autostart del perfil).

## Perfil laptop

Todo lo del perfil está en `profiles/laptop/` y la tabla completa de binds en `profiles/README.md`.

- **Pantalla y GPU**: depende del MUX (`gpu-primary-guard` decide en cada arranque). En modo
  híbrido Xorg corre en la Radeon (`20-amd-primary.conf`) y la RTX queda para offload (`prime-run`) y CUDA, y puede apagarse. En modo
  dGPU el panel está cableado a la RTX y Xorg corre en ella; CUDA funciona igual. `panel-mode` pone 2560x1600 a 240 Hz al iniciar.
  Escala 1.6 con `Xft.dpi: 154`; GTK, iconos, fuente y cursor (Bibata) los reparte `xsettingsd`.
- **Binds y reglas**: los de Hyprland/Ambxst (`binds.lua`, `windowrules.lua`) traducidos a i3;
  ganan sobre los de Aylur. Resize en `Super+Shift+N`.
- **Teclas ROG**: brillo, volumen, micrófono, touchpad (`Fn+F10`), perfil (`Fn+F5`, lo cambia el
  propio kernel y el bind solo notifica), brillo del teclado (`Fn+F4`; el teclado solo soporta el
  modo Static de Aura) y la tecla ROG/M4, que abre el panel `rog`.
- **Panel ROG** (`aylur-shell toggle rog`): sustituye a rog-control-center (el paquete de Arch está
  compilado solo para Wayland). Habla con asusd por D-Bus: perfil (actual, con corriente, con
  batería), límite de carga, brillo y color del teclado, overdrive, grupo PPT y límites de potencia,
  y curvas de ventilador editables. MUX y dGPU se muestran de solo lectura.
- **Gestos**: deslizar con 3 dedos en horizontal cambia de workspace (XInput 2.4, dentro de
  aylur-shell). `AYLUR_SHELL_GESTURES=0` los desactiva.
- **picom**: `glx` con vsync y damage, esquinas de 16 px, sombra como Hyprland, blur ligero y
  opacidad 0.95 solo en kitty, animaciones de abrir/cerrar y un slide al cambiar de workspace
  que sigue la dirección, como en Hyprland (ver [picom](#picom)).
- **Autostart**: kitty en el workspace 1, Telegram (7), Serein (6) y elecwhat (8) si están
  instalados, agente de polkit, xsettingsd y xss-lock (solo bloquea antes de suspender; la
  pantalla no se apaga por inactividad).
- **Colores en i3**: ver [Colores en i3](#colores-en-i3); son iguales en los dos perfiles.

## Colores en i3

En los dos perfiles (todo vive en `profiles/common/`): kitty, zsh y GTK usan la paleta de la
barra (grises en lugar de azul) y kitty, zsh, lsd y GTK siguen su modo claro/oscuro. En la laptop,
Hyprland conserva sus colores.

- Al cambiar de tema, aylur-shell ejecuta `~/.config/aylur-shell/on-theme <dark|light>` si
  existe. Es `theme-mono` (enlazado también en `~/.config/i3-local/theme-mono`, que el `i3.conf`
  de cada perfil corre al iniciar con `apply` antes de lanzar xsettingsd). Copia la paleta de
  kitty del modo a `~/.local/state/theme-mono/kitty.conf` y le manda `SIGUSR1` a kitty (recarga en
  vivo), escribe el modo para zsh y cambia `lsd/colors.yaml`.
- kitty: `~/.xprofile` exporta `KITTY_CONFIG_DIRECTORY=~/.config/i3-local/kitty`, que incluye el
  `kitty.conf` normal, `color.ini` y la paleta del modo. Sin `~/.config/kitty/kitty.conf` (VM
  recién instalada) kitty ignora ese `include` y solo lo avisa en stderr.
- kitty en Kali: el paquete de Debian arranca su Python con `-OO` y solo trae los `.pyc` normales,
  así que cada ventana recompilaba ~60 módulos. En mi Kali diaria (2 vCPU) tardaba 1.5 s en abrir
  y desde el host se veía a los 1.9 s; con los `.opt-2.pyc` baja a 0.5 s (0.7 s desde el host).
  El instalador los genera con `/usr/local/sbin/nosfeik-kitty-pyc` y deja un hook de apt
  (`/etc/apt/apt.conf.d/90nosfeik-kitty-pyc`) que los regenera cuando se actualiza Python o kitty.
  En Arch el paquete ya los trae.
- zsh y lsd: `~/.zshrc` carga `~/.config/i3-local/shell/mono.zsh` si `XDG_SESSION_TYPE=x11`, y
  ese carga `ansi.zsh` (`LS_COLORS`, zsh-syntax-highlighting y Powerlevel10k). `lsd/colors.yaml`
  es lo mismo para lsd. Los dos usan números ANSI (0-15) en lugar de RGB, así que el tema lo
  pone kitty con `color.ini` (oscuro) o `color-light.ini` (claro) y no hay versiones por modo.
  Para cambiar el tema de la terminal basta con cambiar esos dos archivos.
- GTK: en claro, los colores del blog (fondo `#fdfdfd`, texto `#1f1f1f`, acento `#1d4ed8`); en
  oscuro, los grises de la barra. GTK4/libadwaita: `gtk-4.0/gtk.css` trae los dos modos con
  `@media (prefers-color-scheme)` y `theme-mono` cambia `color-scheme` en gsettings, que libadwaita
  solo ve por el portal (`xdg-desktop-portal-gtk`); las apps abiertas cambian en vivo. GTK3: el
  tema por xsettingsd, `nosfeik-dark` (adw-gtk3-dark) o `nosfeik-light` (adw-gtk3 sin variante
  oscura, porque `settings.ini` pide prefer-dark), cada uno con los colores de su modo; también
  cambian en vivo. GTK4 sin libadwaita (pavucontrol) usa el tema nosfeik del mismo
  modo, con la paleta concreta `Default-dark.css`/`Default-light.css`: el recurso
  `gtk-dark.css` de GTK reciente puede elegir reglas claras mediante media queries.
  Ambos temas traen `gtk-dark.css` como enlace a `gtk.css` para respetar el modo
  elegido incluso si `settings.ini` pide variante oscura. `gtk-3.0/gtk.css` queda vacío:
  GTK3 lo lee una sola vez al abrir la app y sus colores taparían los del tema nuevo. xsettingsd lee `~/.local/state/theme-mono/xsettingsd.conf`,
  que sale de la plantilla del perfil (`profiles/<perfil>/xsettingsd.conf`, enlazada en
  `~/.config/xsettingsd/`) cambiando solo `Net/ThemeName`. La de la laptop trae DPI 154, Bibata y
  fuentes; la de la VM, DPI 96 y cursor 24. `theme-mono restore` (startup de Hyprland, solo
  laptop) devuelve `gtk.css`, lsd y `color-scheme`.
- Iconos: `nosfeik-grey` toma las carpetas de kora-pgrey y hereda el resto de WhiteSur-dark; si no
  está (Kali), de Papirus-Dark, y si tampoco, de Adwaita. `~/.local/share/icons/nosfeik-grey` es
  una carpeta real: `index.theme` enlazado al repo y `places/scalable{,@2}` enlazados a donde esté
  kora-pgrey. Si no hay kora-pgrey, `install.sh` lo baja del último release de
  [bikass/kora](https://github.com/bikass/kora) a `~/.local/share/icons/kora-pgrey`.
- lsd: `colors.yaml` solo se usa con `color.theme: custom` en `~/.config/lsd/config.yaml`. Si no
  existe, `install.sh` lo crea con eso; si existe sin `custom`, solo avisa.
- Paquetes (los dos perfiles): xsettingsd, dconf, gsettings-desktop-schemas, xdg-desktop-portal,
  xdg-desktop-portal-gtk, lsd y adw-gtk3 (`adw-gtk-theme` en Arch; en Kali el paquete si apt lo tiene y si no el release de
  [lassekongo83/adw-gtk3](https://github.com/lassekongo83/adw-gtk3) en `/usr/share/themes`). En la
  VM además `papirus-icon-theme`. En Kali, lsd y Papirus se saltan si apt no los tiene.

## Notas

### Portapapeles

- Registra cada copia (texto e imágenes PNG) sin sondear: XFixes avisa cuando cambia el dueño del
  portapapeles. Detecta URL, colores `#rrggbb` e imágenes.
- **Solo en memoria**. Lo fijado (solo texto) se guarda en `~/.cache/bar-daemon/clipboard-pins.json`.
  Las copias marcadas por gestores de contraseñas (`x-kde-passwordManagerHint`) no se guardan nunca.
- Solo la selección CLIPBOARD (Ctrl+C), no PRIMARY.

### Resolución de la VM

- Lista los modos de la salida conectada (RandR); elegir uno ejecuta `xrandr --output <salida> --mode <modo>`.
- Cuando cambia el tamaño de pantalla, aylur-shell reabre la barra, reajusta los gaps de i3 y fuerza
  un repintado completo. Con VMSVGA sin aceleración 3D, Kali usa Xorg `modesetting` sin glamor y
  tras un cambio de tamaño solo llegan a la pantalla las zonas que se vuelven a dibujar.
- La aceleración 3D de VirtualBox no hace falta; en hosts con GPU AMD puede tumbar la VM
  (fallo en `amdxx64.dll`).

### Clima

- Datos de [Open-Meteo](https://open-meteo.com/) (sin API key) para Ciudad de México
  (`CITY`, `LATITUDE` y `LONGITUDE` en `shell/src/services/weather.rs`), en °C.
- Se piden con `curl` en un hilo aparte al iniciar, cada 15 min y con `aylur-shell weather refresh`
  (el botón del icono). Si falla, reintenta con backoff (30 s hasta 15 min) y en cuanto vuelve a
  haber ruta por defecto.
- El último dato bueno se guarda en `~/.cache/bar-daemon/weather.json` y se muestra al arrancar.
  Si no hay datos o tienen más de 6 horas, la tarjeta no aparece.

### Teclado

Las distribuciones son las configuradas en X. Para tener varias, descomenta en el perfil la línea
`exec_always --no-startup-id setxkbmap -layout es,us` (con las tuyas).

### Wallpapers

- Lista las imágenes de `~/.config/wallpapers`; las miniaturas se generan una vez y se guardan en caché.
- Al elegir uno, `~/.config/wallpaper` pasa a ser symlink a esa imagen (lo que carga feh al iniciar
  sesión), se aplica al momento y se regenera la miniatura del launcher.
- Desde terminal: `aylur-shell wallpaper list`, `aylur-shell wallpaper file ~/foto.jpg`.

### picom

En VirtualBox y VMware uso el perfil `vm` sin picom: las animaciones de los popups con
xrender sobre SVGA costaban a Xorg ~318 ms por apertura/cierre; sin compositor, ~3 ms.
No instalo picom ni enlazo su config. Al actualizar retiro solo el symlink que apunta a
`profiles/vm` de este repo. La barra conserva el render completo y recorta con SHAPE los píxeles translúcidos
fuera del panel opaco; mantiene sombras inset, de texto y de hijos dentro del panel,
y detecta con XFixes si arranco o paro un compositor, sin sondeo.
En laptop mantengo `profiles/laptop/picom.conf`: `glx`, vsync, damage, blur y animaciones.

Slide al cambiar de workspace: i3 no le avisa al compositor que cambió de workspace, solo hace
unmap de las ventanas del viejo y map de las del nuevo, y picom solo tiene los triggers
`hide`/`show`, sin dirección. Por eso los binds, los botones de la barra y los gestos usan
`aylur-shell workspace <N|next|prev|next_on_output|prev_on_output> [--move|--send]`: antes de
mandarle el comando a i3 pone la propiedad `_AYLUR_WS_DIR` (CARDINAL, 0 = hacia un número mayor,
1 = hacia uno menor) en las ventanas del workspace que se va y del que llega, y espera a que el
servidor X la aplique. picom vigila las propiedades que salen en sus reglas, así que con
`_AYLUR_WS_DIR@ = 1` (el `@` = ventana del cliente, no el frame de i3) elige el slide al revés. Al ir a un número mayor lo nuevo entra desde la
derecha y lo viejo sale a la izquierda; al ir a uno menor, al revés.

- Si el daemon está corriendo, el comando va por su socket y reusa su conexión X; si no, lo hace
  el mismo proceso.
- `--dry-run` marca las ventanas sin cambiar de workspace e imprime qué haría. Para revisar:
  `aylur-shell workspace 3 --dry-run` y `xprop -id <ventana> _AYLUR_WS_DIR`.
- Los cambios que no pasan por `aylur-shell workspace` (los `for_window ... move container to
  workspace` del perfil, `i3-msg workspace ...` a mano) usan la última dirección que tenía cada
  ventana.

## Qué no se pudo replicar idéntico

- **Blur y animaciones de Hyprland** en la VM: i3 no anima ventanas y el blur se quitó por rendimiento.
- **Borde activo translúcido** `rgba(51a4e766)`: i3 no admite alfa en bordes; se usa el mismo azul
  pre-mezclado sobre el fondo de Aylur (`#2e4f6a`).
- **Popups**: en Hyprland eran layer-shell; en X11 son ventanas override-redirect y hacer clic fuera
  los cierra.
- **Popup del reloj**: sin eventos ni clima (requería API key).
- **Red**: sin SSID por /proc ni /sys; se muestra la interfaz y las velocidades.
- **Carátulas**: solo `file://`. Spotify publica URLs `https://` y no se descargan.
- **Bloqueo**: `i3lock` en lugar de `gtklock`.
- **Terminal**: kitty con su tema por defecto (Aylur usaba wezterm).

## Probado / no probado

- `./install.sh --vm --kali` real en Kali Rolling sobre VirtualBox 7.2, desde un snapshot limpio:
  pasa, es idempotente (segunda ejecución sin cambios), no instala Cinnamon/LightDM y no instala
  nada del perfil laptop. En la sesión i3 (ly) se probaron barra, calendario con clima, tema
  claro/oscuro, tray, launcher y autofit a 1920x1080 y 1366x768. ly arranca en tty2 después de
  reiniciar.
- Perfil laptop aplicado a mano en la laptop (Arch, i3 4.25, picom 13) y probado en la sesión real:
  apps GTK, Electron y Java nítidas a 1.6, reglas flotantes, tray con Telegram/elecwhat, panel ROG
  con asusd, teclas Fn, hashcat con CUDA y VMware Workstation 26 (instalados aparte).
- Gestos de 3 dedos probados con un touchpad virtual (`shell/tools/fake-swipe.py`), con el puntero
  sobre Telegram y sobre un workspace vacío. M4 y Fn+F4 probados con `xdotool`.
- `./install.sh --laptop --arch` y `--vm --arch` reales en un contenedor `archlinux:latest`
  (sin X ni systemd): pasan, son idempotentes y crean binario y enlaces; `--vm` no instala nada
  del perfil laptop.
- `./install.sh --vm --kali` real en VMware Workstation 26 (clon de la VM de Kali, `vmwgfx`):
  pasa, es idempotente, instala `open-vm-tools-desktop` y `vmware.conf`; barra, calendario con
  clima, launcher y tema probados a 1280x800, 1920x1080 y 1366x768 con `xrandr`. El ajuste al
  redimensionar la ventana del host y el portapapeles no se probaron (VM sin GUI).
- Las referencias oscuras y los ejemplos de paridad se comparan a 1x y 1.6x;
  quicksettings incorpora el nuevo toggle de tema.
- Referencias claras sin X11: `cd shell && cargo run --release -j6 --example rog -- --shots`
  y `cargo run --release -j6 --example round2_parity -- --light`.
  PNG en `shell/target/light-parity/{1,1.6}/`, para ambas posiciones, incluidos barra,
  calendario, launcher, quicksettings, powermenu, bandeja, ROG, notificaciones y OSD.
- Colores de la barra en la VM (`profiles/common`) con `./install.sh --vm --kali` real en la Kali
  de VMware (dos veces, idempotente): baja adw-gtk3 y kora-pgrey de GitHub e instala Papirus, lsd,
  xsettingsd y el portal. Con la línea de autostart de `profiles/vm/i3.conf` corrida desde i3,
  `aylur-shell theme light|dark` cambia en vivo kitty, lsd, thunar (GTK3) y gnome-calculator
  (GTK4), y escribe el modo, `color-scheme` y el `Net/ThemeName` de xsettingsd. Sin probar ahí: el
  `KITTY_CONFIG_DIRECTORY` de `~/.xprofile` y el autostart en un inicio de sesión real (no se
  volvió a entrar a la sesión), y Papirus-Dark como herencia (kora-pgrey y Papirus estaban).
- **Sin probar**: estos cambios en la laptop (`theme-mono` desde `profiles/common`, el tema GTK3
  `nosfeik-dark`, el portal en la sesión i3). En la laptop, `~/.local/share/icons/nosfeik-grey` pasa de symlink a carpeta real al
  volver a correr `install.sh` (el symlink viejo queda en el respaldo).

## Créditos

Diseño, SCSS original, iconos del power menu y fondos: [Aylur](https://github.com/Aylur/dotfiles/tree/eww).
