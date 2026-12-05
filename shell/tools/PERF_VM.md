# Rendimiento para VM

Base `046306e`, rama `rr-bar-audit`, 2026-12-05, Rust 1.100.1. Sin commits.
Mediciones headless locales, no de VMware/VirtualBox.

- `services/sys{,/battery}.rs`: sondeo inicial; sin batería de sistema no repite
  escaneos ni abre el socket de uevents. Mantiene muestras de CPU/red cada 2 s.
  Baterías instaladas con `present=0` o capacidad ilegible siguen monitorizadas;
  añadir la primera batería después del arranque requiere reiniciar.
- `views/mod.rs`: CPU/RAM/disco/uptime sólo invalidan calendario; reloj/red/batería
  actualizan sus ventanas. Siempre conserva los datos para abrirlas después.
- `ui/images.rs`: limita dimensiones y rutas de iconos, incluidos fallos, a 4096
  entradas por mapa al terminar frame/cerrar ventanas. Conserva la LRU raster de 8 MiB.

Microbancos añadidos antes de modificar producción; medianas de tres procesos
por versión, secuenciales y sin compilaciones simultáneas:

| Banco | Antes | Después |
|---|---:|---:|
| 10.000 muestras de batería, sysfs vacío | 8,762 ms | 0,030 ms |
| Cambios de contexto voluntarios del receptor de batería¹ | 102 | 1 |
| Vistas reconstruidas por 10.000 cambios sólo de CPU | 10.000 | 0 |
| Callback anterior, incluida construcción de vistas | 31,576 ms | 3,063 ms |
| Metadatos retenidos, dimensiones / iconos² | 32.768 / 32.768 | 2048 / 2048 |
| RSS del proceso del banco de metadatos² | 15.776 KiB | 7384 KiB |

¹ Socket privado, 100 datagramas `SUBSYSTEM=block` cada 2 ms, espera de 250 ms;
contador del hilo receptor en `/proc`. Simulación, no frecuencia real de uevents.
² 32 lotes de 1024 claves/mapa, con `end_frame`, sin imágenes; RSS del banco completo.

Banco completo: Xvfb privado 2560×1600, i3, picom xrender, escala 1×, D-Bus/XDG
temporales. Una muestra por versión; cinco ciclos por popup:

| Métrica | Antes | Después |
|---|---:|---:|
| CPU del daemon en 60 s de reposo | 0,04 s | 0,07 s |
| RSS en reposo | 16.496 KiB | 16.616 KiB |
| CPU media/ciclo de seis popups³ | 6,67 ms | 7,00 ms |

³ Calendario, quicksettings, launcher, powermenu, wallpapers, clipboard.
**Sin mejora global demostrada.** Resolución de CPU: 10 ms; diferencia de popups:
un tick en 30 ciclos. El host tiene batería; la ruta sin batería usa el fixture.

Traza separada, 160 teclas a 1×: launcher de 630×640; apertura de 403.200 píxeles.
SHM y `AYLUR_NO_SHM=1`: ambos suben 2760 rectángulos, 7.352.440 píxeles y
29.409.760 bytes del launcher durante el tecleo; mayor rectángulo 120×92,
cero subidas completas. PutImage divide la apertura según el límite del servidor.

Validación: build release y tests con `-j6`, sin warnings; 114 tests de biblioteca
más seis de integración, 13 ignorados (tres microbancos ejecutados aparte).
`verify_pixels.sh vm 0`: 95 + 95 + 7 PNG idénticos byte a byte, diferencia máxima **0**.
Referencias generadas primero desde código original con los comandos del script.

```sh
DISPLAY= cargo test --release --lib -j6 bench_vm -- --ignored --nocapture --test-threads=1
DISPLAY= AYLUR_BENCH_PICOM=1 AYLUR_BENCH_SCALE=1 python tools/bench_round2.py vm-repeat
DISPLAY= CARGO_BUILD_JOBS=6 AYLUR_PIXEL_PROFILE=release sh tools/verify_pixels.sh vm 0
```

Binarios: `target/bench/vm-before/`, `vm-after-binaries/`. Microseries:
`target/vm-{before,after}-micro-{1,2,3}.log`; bancos/trazas:
`target/bench/vm-{before,after,trace-shm,trace-plain}/`. Las trazas usan el modo
`AYLUR_BENCH_TYPING_ONLY=1`, `AYLUR_BENCH_WIRE_TRACE=1`, `AYLUR_X11_TRACE=1`.

Sin cambios en daño/texto ni ciclo de popups; no hay evidencia para retener buffers.
MPRIS/ROG ya esperan eventos; backlight es por comando; reloj sin segundos.
Weather conserva 15 min y sondeo de ruta cada 10 s al fallar.
Queda validar en VM real. No se conectó a `:0` ni se inició/detuvo la barra del usuario.

## Reutilización de popups (base 4417790, 2026-12-05)

La sección C y los `metrics.json`/`c-control-*.txt` de `kali-vmw-new` y
`kali-eww-lab` atribuyen el costo al servidor X con picom, no al daemon.
VMware: calendario 319 ms de Xorg y 66 ms de picom por ciclo; control sin
picom: 2 ms de Xorg/ciclo. VirtualBox: calendario 301 ms de Xorg y 31 ms de
picom/ciclo. Son datos previos de las VM, no mediciones del cambio actual.

- Cierre: UnmapWindow de panel, catcher InputOnly y dimmer. Caché LRU de hasta
  12 ventanas cerradas y 32 MiB de superficies de panel; los dimmers uniformes
  están limitados también por esas 12 entradas. Libera árbol, canvas, máscara
  y SHM al cerrar. Conserva además un único tooltip reutilizable.
- Apertura: conserva XID/GC y acompañantes, reinicia hover, scroll, cursores y
  drag; recalcula layout, posición, tamaño y región de entrada. Actualiza
  catcher/dimmer con el monitor vigente. Puede redimensionar el mismo XID.
- Un pixmap de fondo recibe el frame completo **antes de MapWindow**, también
  en la primera apertura; al mapear no hay un frame vacío ni contenido viejo.
  Las actualizaciones posteriores mantienen ese pixmap y copian sólo el daño.
- Todos los paneles son override-redirect, incluidos launcher y diálogos:
  i3 no los administra ni los reparenta. Eleva dimmer, catcher y panel en ese
  orden; adquiere grab de teclado y foco explícito para los diálogos, y al
  cerrar libera el grab y restaura el foco anterior si sigue siendo válido.
- RandR conserva resolución actual y preferidas al limitar el menú a 14,
  manteniendo el orden por área y la deduplicación de resoluciones.

`tools/bench_round2.py` ahora registra CPU de Xvfb y picom por ciclo y los
XID de cada apertura. Incluye 150 ms tras cerrar para contabilizar trabajo del
compositor. Reposo omitido en esta comparación; escala 1×, 2560×1600, cinco
ciclos por popup, picom xrender, sin trazas de protocolo. CPU de `/proc`, ticks
de 10 ms: resolución por fila 2 ms/ciclo. **Xvfb no reproduce glamor/SVGA3D;
estas cifras no demuestran la mejora en VMware/VirtualBox.**

CPU en **ms por ciclo abrir + cerrar** (no CPU del daemon):

| Popup | Xvfb antes | Xvfb después | picom antes | picom después |
|---|---:|---:|---:|---:|
| systray | 2.00 | 2.00 | 2.00 | 0.00 |
| tray_menu | 2.00 | 0.00 | 0.00 | 0.00 |
| rog | 6.00 | 4.00 | 0.00 | 0.00 |
| calendar | 4.00 | 4.00 | 0.00 | 2.00 |
| media | 0.00 | 0.00 | 2.00 | 0.00 |
| quicksettings | 6.00 | 6.00 | 0.00 | 0.00 |
| powermenu | 14.00 | 12.00 | 0.00 | 0.00 |
| app_launcher | 4.00 | 2.00 | 4.00 | 2.00 |
| clipboard | 4.00 | 4.00 | 0.00 | 0.00 |
| wallpapers | 4.00 | 2.00 | 0.00 | 0.00 |
| display | 2.00 | 2.00 | 0.00 | 0.00 |
| keyboard | 2.00 | 2.00 | 0.00 | 0.00 |

Media de los 12 popups: Xvfb 4.17 → 3.33 ms/ciclo; picom 0.67 → 0.33 ms/ciclo.
Una sola muestra por versión y cuantización gruesa; no atribuir significado a diferencias de un tick.
Antes se crean cinco XID distintos por fila; después se conserva uno en los cinco ciclos de las 12 filas.

Validación final: build release `-j6` y `cargo test -j6`, sin warnings; 116 tests de biblioteca y seis de integración pasan (14 ignorados). `tools/test_reuse.sh` ejecuta el test X11 de reutilización en Xvfb privado con SHM/PutImage a 1× y 1,6×, más replay de Expose y ráfagas de entrada. Comprueba primer frame antes de Expose, XID/catcher, foco y grab/liberación, offset de monitor, expulsión de caché, notificaciones/OSD y barra izquierda/superior. Escala se resuelve al arrancar, como antes.

El banco con i3 + picom comprueba los 12 popups con barra izquierda y superior: Escape, clic exterior, clic interior de calendario/launcher y foco de los seis diálogos; todo pasa. Sin errores X11/render. La comparación de píxeles da **0** en 95 + 95 + 7 PNG (release y comprobación final en debug optimizado).

```sh
DISPLAY= cargo build --release -j6
DISPLAY= cargo test -j6
DISPLAY= sh tools/test_reuse.sh
DISPLAY= CARGO_BUILD_JOBS=6 sh tools/verify_pixels.sh reuse-final 0
DISPLAY= AYLUR_BENCH_PICOM=1 AYLUR_BENCH_SCALE=1 AYLUR_BENCH_IDLE_SECONDS=0 AYLUR_BENCH_CHECKS=1 python tools/bench_round2.py reuse-final
```

Resultados: `target/bench/reuse-before/results.json` y `reuse-final/results.json`; pruebas y compilación: `target/reuse-{build,tests,x11-tests}.log`; píxeles: `target/reuse-final-pixels.log`. Cambios sin commit. No se conectó a `:0` ni se inició/detuvo la barra del usuario. Queda medir la mejora del cambio en las VM reales.
