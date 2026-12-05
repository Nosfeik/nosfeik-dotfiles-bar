# Segunda ronda de rendimiento

Base: `bf43fdbd2c92d432f7643b3678203fa6b3a95da3`, rama `rr-perf2`. Sin commits.
Medido el 4 de diciembre de 2026, Rust 1.100.1, Linux 7.3.6-arch1-2.

## Método reproducible

`tools/bench_round2.py` crea Xvfb 2560×1600×24 sin GLX, i3 con la regla real
`floating enable, border pixel 0, move position 0 0`, D-Bus privado y directorios
XDG temporales. Usa `AYLUR_SHELL_SCALE=1.6`, siete fondos del repositorio y un
fondo de launcher de 640 px idéntico en ambas ejecuciones. No modifica el perfil del usuario.
Las ejecuciones antes/después son secuenciales, sin compilaciones simultáneas.
Se conserva el binario original en `target/bench/before/aylur-shell`.

Muestrea `/proc/PID/stat` para CPU de todos los hilos del daemon y Xvfb;
`smaps_rollup` para RSS/PSS. Reposo: 60 s. Cada popup: cinco ciclos, con miniaturas
preparadas para que su generación asíncrona no se atribuya al popup siguiente.
La ráfaga fría de wallpapers se mide aparte (cinco aperturas separadas 40 ms,
muestreo de RSS cada 20 ms hasta que estén listas las siete miniaturas).
Launcher: 160 letras `a`, 30 ms entre teclas. La resolución de CPU del kernel es
10 ms: diferencias de unos pocos ms/ciclo y pequeñas variaciones de reposo son ruido.
El arranque incluye el sondeo de visibilidad con xdotool; no mide el primer fotón.

```sh
cargo build --release
cargo build --release --examples
AYLUR_BENCH_BINARY=target/bench/before/aylur-shell python tools/bench_round2.py round2-before
AYLUR_BENCH_CHECKS=1 python tools/bench_round2.py round2-after-final
# Diagnóstico separado; no usar sus cifras como benchmark sin instrumentación:
AYLUR_RENDER_TIMINGS=1 AYLUR_BENCH_IDLE_SECONDS=0 python tools/bench_round2.py timings
```

Si se elimina `target/`, el binario base puede reconstruirse en un directorio
temporal con `git archive bf43fdbd2c92d432f7643b3678203fa6b3a95da3 shell eww/assets`
y `cargo build --release --manifest-path <temporal>/shell/Cargo.toml`;
`AYLUR_BENCH_BINARY` acepta la ruta absoluta de ese ejecutable.

JSON, capturas ARGB premultiplicadas y logs completos: `target/bench/round2-{before,after-final}`.
`perf` no está instalado en este entorno; se añadió instrumentación optativa de view/hash,
layout/damage, pintura, subida y área dañada.

## Resultados

| Métrica | Antes | Después |
|---|---:|---:|
| Arranque hasta barra mapeada (ms) | 26.1 | 26.2 |
| CPU en reposo durante 60 s (s) | 0.10 | 0.11 |
| CPU media en reposo (%) | 0.167 | 0.183 |
| RSS/PSS en reposo (MiB) | 16.04/10.68 | 16.23/10.99 |
| RSS/PSS con launcher tras los ciclos (MiB) | 145.34/130.87 | 48.45/39.98 |
| CPU por tecla, launcher (ms) | 9.625 | 4.562 |
| CPU Xvfb al escribir 160 caracteres (ms) | 60 | 60 |
| CPU de ráfaga fría de wallpapers (ms) | 1220 | 380 |
| Pico RSS de esa ráfaga (MiB) | 174.27 | 55.75 |

CPU de abrir/cerrar cada popup con caché preparada, ms por ciclo:

| Popup | Antes | Después |
|---|---:|---:|
| systray | 14.0 | 2.0 |
| tray_menu | 14.0 | 4.0 |
| rog | 70.0 | 54.0 |
| calendar | 20.0 | 10.0 |
| media (sin reproductor en el bus aislado) | 12.0 | <2.0 |
| quicksettings | 20.0 | 10.0 |
| powermenu | 82.0 | 16.0 |
| app_launcher | 66.0 | 28.0 |
| clipboard | 18.0 | 6.0 |
| wallpapers | 30.0 | 14.0 |
| display | 16.0 | 6.0 |
| keyboard | 12.0 | 2.0 |

## Cambios

- `ui/damage.rs`: huellas locales retenidas por elemento; estilo/herencia/geometría
  invalidan el subárbol completo y sus píxeles anteriores. Une regiones pequeñas;
  vuelve al viewport completo al superar 40% de área o 16 regiones. Pruebas de
  cambios reales de reloj, CPU, input, hover y repaint parcial dentro del recorte.
- `ui/x11.rs`: canvas y SHM limitados al panel, layout en las coordenadas originales;
  InputOnly detrás del panel, Escape en overlays, foco normal de diálogos y
  reposicionamiento tras MapNotify y apilado debajo del frame raíz de i3. El dimmer del power menu es una superficie
  de color del servidor, sin canvas/SHM de tamaño monitor. Expose conserva replay.
  Reutiliza máscara, filas de subida y paquete PutImage; blink reutiliza layout.
- `ui/paint.rs`, `layout.rs`: clipping de escrituras sin desplazar los bordes del
  daño; conserva la cobertura exacta de tiny-skia. Cachés de geometría (512 entradas),
  sombras expandidas LRU (8 MiB) y capas temporales (2 MiB). Elimina el Vec temporal
  de capas de texto y las copias/máscaras de inputs rectangulares enteros.
- `ui/hash.rs`, `text.rs`, `images.rs`: hash tipado de estilos y claves/rutas de
  consulta reutilizadas; comprobación de mtime por generación sin recrear sus claves.
- `services/sys.rs`: `iw` cacheado 10 s, incluidos errores, invalidado al cambiar
  interfaz; muestras de CPU sin Vec. Se conservan los 2 s de sys y los uevents de batería.
- `services/media.rs`: espera con Condvar/generación cuando no reproduce; el plazo
  de un segundo existe únicamente mientras reproduce. Tray, teclado, display,
  clipboard, gestos e i3 ya esperan eventos. Blink sólo con input enfocado;
  reloj por sys y OSD con plazos de visibilidad. ROG ya filtra PropertiesChanged;
  no se editaron `services/rog.rs` ni `views/rog.rs`.
- `services/wallpaper.rs`: un solo decodificador/escritor con un rescan pendiente
  agrupado. Evita picos por decodificaciones duplicadas y carreras al renombrar
  el mismo temporal; la base produjo un error ENOENT durante la ráfaga fría.
- Ajustes de Clippy en FFI Pulse, conversión de tray y tipos de fixtures; documentación,
  `examples/round2_parity.rs` y el banco en `tools/bench_round2.py`.

## Validación y límites

- `cargo build --release`, `cargo build --release --examples`, `cargo test` y
  `cargo clippy --all-targets -- -D warnings`: pasan sin warnings.
- Tests normales: 69 de biblioteca y cuatro de integración. Los nueve ignorados
  son microbenchmarks/pruebas que necesitan X; Expose se ejecutó aparte y pasó
  con MIT-SHM y PutImage.
- Paridad: 179 PNG distintos (95 legacy, 7 escalados, galería de regresiones,
  16 de batería, 4 de ROG y 56 paneles/posiciones/escalas), diferencia máxima de
  canal **0**, incluyendo ambas escalas 1× y 1.6×. Las capturas de la VM son la
  referencia de los ejemplos; la comparación aquí es contra la salida del motor
  original, no una afirmación de igualdad nueva con eww.
- Los 24 controles de popup (12 × left/top) cierran con clic exterior y Escape;
  los seis diálogos mantienen foco. Los clics internos en calendario/launcher
  mantienen abierto el panel. Las posiciones coinciden con el layout anterior;
  al comparar el power menu se incluye el alpha del dimmer separado.
- No se verificó un compositor picom real, otros WM, múltiples monitores ni
  hardware de batería/Wi-Fi. La superficie uniforme del dimmer sigue teniendo
  tamaño monitor en el servidor X para conservar el oscurecimiento.
- Se reutilizan buffers y claves en las rutas calientes. No se certifica cero
  asignaciones internas de tiny-skia/x11rb ni de texto nuevo; cachés frías,
  geometrías nuevas y cambios de contenido pueden asignar memoria.

## Instrumentación de la ruta de escritura

Ejecución separada con `AYLUR_RENDER_TIMINGS=1`: 174 frames parciales del launcher.
Medianas: view/hash 15 µs; layout/damage 146 µs; pintura 3352 µs;
subida 117 µs. Área dañada mediana: 5.9% del panel recortado.
Estos tiempos incluyen frames de blink además de escritura; no sustituyen los ms/tecla
medidos sin instrumentación. Los logs quedan en `target/bench/timings/`.
