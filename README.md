# nosfeik-dotfiles-bar

Mi barra para **i3 (X11)**, escrita en **Rust**. Está basada en la barra `eww` de
[Aylur](https://github.com/Aylur/dotfiles/tree/eww), pero ya no usa eww: todo es un solo binario
(`aylur-shell`) que dibuja la barra, los popups, las notificaciones y los OSD directo sobre X11.

Funciona igual en una laptop (nativo) y en una máquina virtual. Un solo repo, una sola rama.

![Barra con el panel de ajustes rápidos](docs/img/panel.png)

## Instalación

```bash
git clone https://github.com/Nosfeik/nosfeik-dotfiles-bar ~/nosfeik-dotfiles-bar
cd ~/nosfeik-dotfiles-bar
./install.sh --laptop --arch    # o: ./install.sh --vm --kali
```

Sin flags te pregunta dónde lo instalas (VM o laptop) y te deja elegir con casillas qué componentes
instalar: fuentes, temas, terminal, Nautilus, ly. Después cada paso sale con su ✓ y su tiempo; lo que
imprime cada paso va a `~/.local/state/nosfeik-dotfiles-bar/install.log`. Con `--plain` sale todo
línea por línea, como antes.

Córrelo como tu usuario normal, pide `sudo` cuando lo necesita. Al terminar, cierra sesión y entra
a la sesión **i3**. Para actualizar este repo: `git pull` y otra vez `./install.sh`.
Un checkout del predecesor **dotfiles-eww** no comparte historia con este repo: no se puede
actualizar con `git pull`; haz un clon nuevo de `nosfeik-dotfiles-bar`.

Desde una Kali sin escritorio también jala en una línea. Sin flags abre el menú y el checklist:

```bash
curl -fsSL https://raw.githubusercontent.com/Nosfeik/nosfeik-dotfiles-bar/main/bootstrap.sh | bash
```

Con `--vm` (o `--laptop`) elige el perfil directamente, sin menú ni checklist, con los
componentes predeterminados. Puedes omitir componentes con `--no-*`:

```bash
curl -fsSL https://raw.githubusercontent.com/Nosfeik/nosfeik-dotfiles-bar/main/bootstrap.sh | bash -s -- --vm
```

| Perfil | Para qué |
|---|---|
| `--laptop` | Nativo. picom con GPU (glx), blur y animaciones, atajos de Hyprland, teclas de la ROG. |
| `--vm` | VirtualBox o VMware. Sin picom: bajo Xorg de ~318 ms a ~3 ms por apertura/cierre de popup; atajos de Aylur y resolución automática. |

## Qué trae

- Barra vertical u horizontal con workspaces, reloj, tray y estado (volumen, red, batería, notificaciones).
- Panel de ajustes rápidos con volumen, brillo, red, no molestar, micrófono y modo oscuro.
- Notificaciones con acciones (Responder, etc.) y OSD de volumen, brillo y perfil de energía.
- Launcher de apps, portapapeles, wallpapers, calendario con clima, menú de apagado.
- En la laptop: panel ROG (perfiles, límite de carga, teclado) y gestos de 3 dedos.

<p>
  <img src="docs/img/launcher.png" height="300" alt="Launcher">
  <img src="docs/img/calendario.png" height="300" alt="Calendario">
</p>

![Menú de apagado](docs/img/apagado.png)

## Terminal

También vienen mis dotfiles de terminal, iguales en laptop y VM:

| | Qué es |
|---|---|
| kitty | JetBrainsMono Nerd Font, padding, cursor con estela, tabs abajo. |
| zsh | Powerlevel10k, autosuggestions, syntax highlighting, fzf. |
| lsd y bat | `ls` y `cat` con íconos y colores. |
| Colores | En i3 todo sigue los grises de la barra, en modo oscuro o claro. |

Lo personal de cada máquina (PATH extra, alias, llaves de API) va en `~/.zshrc.local`, que no
se sube al repo.

## Consumo

Medido con la barra en reposo durante 60 s:

| | CPU | RAM |
|---|---:|---:|
| Laptop (2560x1600, escala 1.6) | 0.17 % de un núcleo | 44 MB |
| VM Kali (1920x1080, 2 vCPU) | 0.07 % de un núcleo | 35 MB |

Contra la versión original con eww, en la misma VM y con el mismo benchmark:

| | eww | aylur-shell |
|---|---:|---:|
| CPU en reposo | 0.140 % | 0.032 % |
| RAM en reposo | 115 MB | 24 MB |
| Abrir y cerrar un popup | 525 ms de CPU | 10 ms |
| Una tecla en el launcher | 132 ms de CPU | 3.5 ms |

El binario pesa 8 MB. El detalle del benchmark está en
[`shell/tools/BENCH_FINAL.md`](shell/tools/BENCH_FINAL.md).

## Atajos principales

| Atajo | Qué hace |
|---|---|
| `Super + Enter` | Terminal (kitty) |
| `Super + D` | Launcher |
| `Super + A` | Ajustes rápidos |
| `Super + V` | Portapapeles |
| `Super + ,` | Wallpapers |
| `Super + Shift + Q` | Menú de apagado |
| `Print` | Captura de una región |

En el perfil laptop los demás atajos son los de Hyprland; en el de VM, los de Aylur.

## VMs en i3

En **VMware** uso su Full Screen (`Ctrl+Alt+Enter`): llena la pantalla sin menú ni sidebar.
El fullscreen de i3 deja todo eso encima. Con Tools, Super va al guest con el mouse dentro de
la consola y al host al salir; `Ctrl+Alt` suelta el teclado sin mover el mouse.

Si la consola de VMware se queda negra o con pedazos de otras ventanas, es porque la ventana no se
veía cuando la VM arrancó: si arranca directo en Full Screen o en un workspace que no tienes en
pantalla, el render Vulkan de VMware falla desde el inicio (en el log sale
`vkAcquireNextImageKHR() failed`) y ya no se recupera. Arráncala en ventana y con su workspace a la
vista; después ya puedes cambiar de workspace o entrar con `Ctrl+Alt+Enter`. Si ya se rompió, no
hace falta apagarla: suspéndela y reanúdala con la ventana a la vista. VMware arranca en Full Screen
si la apagaste estando en Full Screen; con la VM apagada quita `gui.lastPoweredViewMode` del `.vmx`. No le pongas `mks.enableGLRenderer`: en Linux
Workstation solo tiene el render Vulkan, y sin él la VM se queda sin aceleración y va lenta.

En **VirtualBox** uso escalado (`Host+C`, Host normalmente es Ctrl derecho), o fullscreen de i3
(`Super+F`; en passthrough, `Ctrl+Alt+F`) con la mini-toolbar apagada:

```sh
VBoxManage setextradata global GUI/ShowMiniToolBar false
```

`Host+F` con la mini-toolbar deja todo negro: i3 pone esa ventana en fullscreen y oculta
la de la máquina. Sin mini-toolbar, `Host+F` ya llena la pantalla bien.

Para que Super+N cambie de workspace con el mouse fuera de la VM, VBox no debe agarrar el
teclado apenas recibe el foco (con AutoCapture prendido, que es el default, se lo queda hasta
que lo sueltas con Host):

```sh
VBoxManage setextradata global GUI/Input/AutoCapture false
```

Con passthrough, `Ctrl+Alt+1..9,0` cambia al workspace 1..10 y `Ctrl+Alt+←/→` al anterior/siguiente.
Si VBox tiene el teclado agarrado, primero lo suelto con Host. Estos ajustes los hago yo;
el instalador no cambia las preferencias de VirtualBox.

## Estructura

| Ruta | Qué hay |
|---|---|
| `shell/` | La barra en Rust. Ver [`shell/ARCHITECTURE.md`](shell/ARCHITECTURE.md). |
| `i3/` | Config base de i3 y scripts. |
| `profiles/` | Lo que cambia entre laptop y VM: atajos, picom, Xresources. |
| `eww/assets/` | Imágenes: wallpapers, avatar, íconos del menú de apagado. |
| `install.sh` | Instalador para Kali y Arch. |

Todo lo demás (qué instala, cómo probar, notas de cada parte) está en [`docs/DETALLES.md`](docs/DETALLES.md).

## Créditos

- [Aylur](https://github.com/Aylur/dotfiles/tree/eww): el diseño original de la barra, los
  íconos del menú de apagado y los wallpapers. Este repo es un port de su rama `eww`.
- [Phosphor Icons](https://phosphoricons.com): los íconos de la barra.

Licencia: [CC BY-NC 4.0](LICENSE), la misma del repo de Aylur.
