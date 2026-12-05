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
