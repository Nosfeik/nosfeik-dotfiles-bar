# aylur-shell: reescritura sin eww

Objetivo: reemplazar **eww + bar-daemon** por un solo binario Rust (`aylur-shell`) que dibuja
la barra y todas las ventanas directamente sobre X11, con el mismo look que el SCSS de Aylur.
La prioridad es rendimiento en una VM de VirtualBox sin aceleración 3D: poca RAM, CPU en
reposo casi cero, sin GTK, sin procesos auxiliares, sin JSON entre procesos para la UI.

## Stack

| Pieza | Crate | Por qué |
|---|---|---|
| Conexión X11, ventanas, eventos, EWMH, MIT-SHM | `x11rb` (RustConnection) | Rust puro, ya se usa en bar-daemon |
| Raster | `tiny-skia` | CPU, rápido, antialiasing, rounded rects |
| Texto | `cosmic-text` | shaping, fallback de fuentes (Nerd Fonts) |
| SVG (iconos de apps) | `resvg` / `usvg` | |
| Imágenes (wallpapers, carátulas, iconos PNG) | `image` (jpeg, png) | |
| Teclado (input de texto en launcher/clipboard) | `xkbcommon` (feature `x11`) | keysyms → texto |

Nada de gtk, glib, cairo, winit ni wgpu.

## Layout del crate

```
shell/
  src/main.rs         CLI: `aylur-shell` (daemon) | `aylur-shell <comando ...>` (cliente IPC)
  src/bus.rs          servicios → UI (reemplaza hub.rs). CONTRATO, no cambiar firmas sin avisar.
  src/ipc.rs          socket unix: mismos comandos que bar-daemon (sin `listen`)
  src/services/       módulos portados de bar-daemon/src (sys, i3, pulse, pulse_ffi,
                      notifications, media, apps, clipboard, display, keyboard,
                      wallpaper, util). eww.rs desaparece.
  src/ui/
    element.rs        API declarativa (Element, Style, builders). CONTRATO.
    mod.rs            trait App, WindowSpec, Effect, run(). CONTRATO.
    (resto)           motor: x11 backend, layout, paint, texto, imágenes, input. Libre.
  src/views/          barra (vbar/hbar), popups y ventanas. Construyen Elements.
  src/theme.rs        paleta en ejecución y medidas constantes del SCSS de Aylur.
```

## Modelo

Estilo Elm, un solo hilo de UI:

1. Los servicios corren en sus hilos (igual que en bar-daemon) y llaman
   `bus::publish(topic, &serde_json::Value)`. Mismos topics y mismo JSON que hoy, así que el
   port de servicios es casi copiar y pegar.
2. `bus` deduplica, guarda el último valor y despierta el loop de la UI (eventfd/pipe).
3. El loop llama `App::on_topic`, luego `App::view(window)` para cada ventana abierta cuyo
   contenido pudo cambiar, hace layout + paint con tiny-skia y sube el buffer con
   MIT-SHM `PutImage` (fallback a `PutImage` normal).
4. Clicks/scroll/teclas producen `Msg` del App → `App::update` → `Vec<Effect>`.
5. Los comandos IPC (`aylur-shell toggle calendar`, binds de i3) llegan por `bus` como
   `Inbound::Command` y el App los convierte en `Msg`.

Reglas de rendimiento:
- Cero polling en la UI. El loop duerme en `poll()` sobre el fd de X11 y el fd del bus.
  Único timer permitido: animaciones activas y el cursor del input.
- Redibujar solo ventanas abiertas y solo si su `view` cambió (comparar el árbol con el
  anterior o un hash), y subir solo el rectángulo dañado cuando sea práctico.
- Caches: glifos/layout de texto, imágenes decodificadas y escaladas por (ruta, tamaño),
  SVG rasterizado por (ruta, tamaño).
- Ventanas cerradas = destruidas (no unmapped con buffers vivos), salvo la barra.
- Release con `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`.

## Ventanas (equivalencias con eww/yuck/windows.yuck)

| Nombre | Tipo X11 | Notas |
|---|---|---|
| `bar_left` / `bar_top` | dock, override-redirect | i3 deja el hueco con gaps (como hoy) |
| `calendar`, `media`, `quicksettings`, `display`, `keyboard` | override-redirect, ventana recortada al panel + InputOnly exterior | click fuera = cerrar; el panel se pega al lado de la barra |
| `notifications_popup`, `osd`, `lock_osd` | override-redirect, sin input en la zona transparente | |
| `powermenu`, `app_launcher`, `clipboard`, `wallpapers`, `rog` | managed, `_NET_WM_WINDOW_TYPE_DIALOG`, recortado al panel, con foco de teclado | i3/config ya los flota sin borde; `wallpapers` se pega a la barra y se cierra con click fuera |

Transparencia: mantengo ARGB32 y colormap propio. Detecto el compositor por `_NET_WM_CM_S<screen>`
y sigo cambios con XFixes, sin sondeo. Sin compositor recorto cada panel con SHAPE
(alfa 255, sin márgenes translúcidos); el raster es idéntico con y sin compositor,
incluidas sombras inset, de texto y de hijos sobre el panel opaco. Las esquinas
antialias requieren mezcla y quedan fuera de SHAPE.
En VM quito picom: Xorg pasa de ~318 ms a ~3 ms por apertura/cierre de popup.

## Motor (`src/ui/`)

`layout.rs` (medir + colocar), `paint.rs` (tiny-skia), `text.rs` (cosmic-text, caché de
shaping y de pixmaps por color), `images.rs` (imágenes/SVG/iconos por ruta+tamaño), `style.rs`
(hover/pressed + herencia de texto), `hash.rs` (huella del frame), `keys.rs` (xkbcommon),
`x11.rs` (ventanas, eventos, subida). `src/lib.rs` expone `bus` y `ui` para los ejemplos;
`main.rs` los importa en la raíz, así que `crate::ui` sigue funcionando en el binario.

Semántica de tamaños (como GTK3 + eww):
- `margin` fuera del borde; `padding` y `border_width` dentro.
- `min_width`/`min_height` son de la caja de contenido (CSS de GTK); `width`/`height`
  (`:width` de eww) y `max_*` son de la caja con borde.
- `Align::Fill` (default de las cajas) estira aunque haya `width`; para un tamaño fijo usar
  `Start`/`Center`/`End`. Solo `max_*` limita un `Fill`.
- Un `Box` no estira a sus hijos en el eje principal salvo `expand` (un `button` de GTK es un
  bin: si se imita con `row(vec![hijo])`, poner `hijo.expand(true)`).
- Hover/pressed: solo pisan los campos `Some`/no-default; `opacity` solo si no es 1.0 ni 0.0.
  `:hover` aplica al elemento bajo el puntero y a sus ancestros.
- `content_rects` (elementos con fondo, sombra exterior, handler o que no son contenedores)
  define la región de entrada de los overlays `click_through` y qué cuenta como "afuera".

Rendimiento: cada ventana conserva el árbol, layout, huellas por elemento y canvas RGBA/BGRA.
El diff invalida los subárboles con estilo/geometría cambiados, incluyendo su área anterior;
une rectángulos cercanos y vuelve al frame completo si superan el 40% del viewport o 16 regiones.
La pintura conserva el origen de rasterización y recorta escrituras con una máscara reutilizable;
los blits enteros usan límites de rectángulo y no una máscara de cobertura. Cada región se sube
por separado con MIT-SHM, o PutImage con un buffer de empaquetado reutilizable (`AYLUR_NO_SHM=1`).
Expose sólo repite los píxeles ya guardados. Las fuentes, sombras expandidas (LRU de 8 MiB),
geometría vectorial (512 entradas), rasters de texto e imágenes y capas temporales tienen caché.
El blink reutiliza el layout si no hay otro cambio pendiente.

Los popups se disponen en las coordenadas originales del monitor, pero la ventana y los buffers
sólo abarcan la tinta del panel, con sus sombras. Eventos y regiones Shape se trasladan al mismo
espacio de layout. Una ventana InputOnly cubre el monitor detrás del panel para cerrar por clic
exterior. Los overlays toman el teclado mientras están abiertos para Escape; los diálogos
siguen administrados y enfocados por i3. Tras MapNotify se restaura su posición para convivir
con la regla heredada `move position 0 0`. El oscurecimiento del powermenu usa una ventana de
color uniforme con `background_pixel`, sin canvas ni segmento SHM de tamaño monitor.

Diagnóstico: `AYLUR_RENDER_TIMINGS=1` imprime tiempos de view/hash, layout/damage, pintura,
subida y área dañada. `tools/bench_round2.py` mide el daemon bajo Xvfb 2560×1600 a 1.6×;
`AYLUR_BENCH_CHECKS=1` añade capturas, foco, Escape y clic exterior en ambas posiciones.
`round2_parity` genera fixtures de todos los paneles a 1× y 1.6×; el test `ui::damage`
compara transiciones parciales y ventanas recortadas con repintados completos.

## Referencia visual

El look a igualar era el de eww corriendo en la VM. Hay capturas en
`shell/reference/*.png` (una por ventana) tomadas de la VM. El SCSS de Aylur (`eww/scss/`) era la
fuente de verdad para colores, radios, paddings y tamaños de fuente; ya está traducido en
`src/theme.rs` y se borró del repo junto con el yuck y `bar-daemon/` (siguen en el historial de
git: `git show 19b9a70:eww/scss/`).

## HiDPI (X11)

Al arrancar se resuelve una sola escala global: `AYLUR_SHELL_SCALE` si existe,
si no `Xft.dpi` de `RESOURCE_MANAGER` en la raíz X11 dividido entre 96, y por
último 1.0. Se limita a [1, 4]; valores inválidos/no finitos usan 1.0.
Por ejemplo, `AYLUR_SHELL_SCALE=1.6 aylur-shell`; con `Xft.dpi: 154` se obtiene
154/96 automáticamente. Cambios posteriores de DPI requieren reiniciar.

Las vistas y `WindowSpec` conservan unidades lógicas. `ui/scale.rs` convierte
cada árbol nuevo (incluidos hover/pressed) a píxeles físicos antes del layout,
redondeando las longitudes después de multiplicar. A 1.0 la conversión es una
identidad para conservar también el tratamiento CSS anterior de fracciones.
El contexto escala la fuente heredada, tamaños intrínsecos de imágenes y
medidas internas de sliders/inputs; texto, SVG, imágenes y sombras se rasterizan
directamente a su tamaño físico. No se amplía un framebuffer de 1x.

X11 convierte grosor de docks y rectángulos de overlays/dialogs; los overlays
sin rectángulo se disponen sobre el monitor físico y recortan su ventana al contenido. `Screen` para
las vistas es el tamaño lógico redondeado. Punteros/eventos, nodos de layout,
regiones Shape y detección de clicks fuera comparten coordenadas físicas.
Tooltips se miden escalados y se colocan desde el puntero físico. Los gaps de
i3 usan la misma escala y constantes que el dock: 85/56 a 1.6.

`render_to_png` y `render_to_png_at` mantienen el render determinista de 1x;
`render_to_png_scaled` acepta un árbol y tamaño lógicos, una escala explícita
y un puntero físico para comprobar HiDPI sin X11. Los colores, opacidades,
fracciones de progreso/posición de imagen, ángulos y tiempos no se escalan.

## Tema en ejecución

`theme.rs` conserva `Theme::{Dark, Light}` en un `AtomicU8`, con oscuro por defecto.
Las vistas consultan funciones de color al construir el árbol; las medidas siguen
siendo constantes. El hilo UI es el único que cambia el tema. El arranque restaura
`$XDG_CACHE_HOME/bar-daemon/theme` antes de iniciar servicios y ventanas; un archivo
inexistente o inválido usa oscuro. El cambio persiste mediante archivo temporal y
rename antes de publicar la paleta. Un error de escritura conserva el tema anterior.

`theme dark|light|toggle` usa el mismo socket IPC y la cola de comandos UI que las
ventanas. El botón pequeño «Modo oscuro» de quicksettings envía `Msg::ThemeToggle`;
encendido significa oscuro, con indicador de luna/sol. Ambos caminos producen
`Effect::Repaint`: se reconstruyen todos los árboles abiertos, se repinta y sube el
frame completo, y se retira el tooltip anterior. Se conservan ventanas, foco,
selecciones y temporizadores. Los rasters de texto y sombras incluyen sus colores
en la clave; las curvas SVG de ROG también incluyen la paleta en su nombre de caché.

Fuentes históricas de las reglas:

- `f67479b^:eww/scss/colors_{dark,light}.scss`: charm oscuro y GNOME claro; en claro,
  fondo `#fff`, texto, hover y texto sobre acento `#1f1f1f`.
- `eww/scss/{variables,common}.scss` y `widgets/`, `windows/` de esa misma revisión:
  mezclas y transparentize, fondos de botones y widgets, bordes de popover,
  floating_widget, sombras, text-shadow y troughs. Las fórmulas se conservan en ambos
  temas, incluidos los bordes blancos de opacidad mínima. `darkened` cambia de sombra
  interior oscura a fondo blanco al 50% sobre la carátula; powermenu elige `light-*.png`.
- `b927f03:.config/ags/scss/{variables,common,light,dark}.scss`: distinción entre
  color de texto del panel y `$shader_fg` (fondo en claro, primer plano en oscuro),
  y capa translúcida clara de `shader`. Las vistas actuales de media usan el mixin
  `darkened` de eww; `shader_fg()` conserva la regla AGS para capas shader.
- `b927f03:.config/ags/modules/darkmode.js` y
  `.config/ags/layouts/widgets/quicksettings.js`: botón pequeño, estado activo =
  oscuro e indicador luna/sol. No se importan las medidas AGS, que son distintas.

Para texto donde la paleta heredada deja acentos pálidos o alfa ilegible sobre blanco,
`readable_text` conserva el matiz y reduce luminosidad hasta contraste WCAG de 4.5
contra `#cfcfcf` (hover sobre widget claro); también cumple sobre blanco. Se aplica
solo a la herencia de texto y placeholders, sin alterar rellenos ni bordes. En oscuro
es una identidad exacta, incluido alfa. Los fondos, sombras y opacidades siguen el SCSS.
Las muestras RGB del teclado representan colores del hardware y no cambian con el tema.

Validación sin conexión al X de la sesión:

```sh
cd shell
cargo build --release -j6
cargo build --release --examples -j6
cargo test -j6
DISPLAY= target/release/examples/rog --shots
DISPLAY= target/release/examples/round2_parity --light
```

`round2_parity --light` fija el tema en el proceso del ejemplo, usa caché propia y
escribe `target/light-parity/{1,1.6}/{Left,Top}-*.png`, con datos de launcher y
notificaciones de prueba. Sin `--light` sigue generando los fixtures oscuros en
`target/round2-parity/`. Las comparaciones oscuras deben ser idénticas, salvo la
adición intencional del toggle en quicksettings; las capturas históricas no se editan.
`tests/theme_runtime.rs` comprueba comandos, persistencia, restauración, repintado y
errores de caché en un proceso aislado. Las pruebas de contraste no modifican el global.
