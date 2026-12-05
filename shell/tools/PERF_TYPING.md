# CPU de X11 al escribir en el launcher

Rama `rr-typing`, base `75837ba`, cambios sin commit. Medición local del 4 de diciembre de 2026.
Estos resultados son del host local; no son nuevas mediciones de la VM Kali ni de eww.

## Método y resultados

Xvfb privado 2560×1600×24 sin GLX, i3 y picom con backend xrender, sin acceder a `:0`.
Mismo harness, aplicaciones y assets en ambas versiones. Cada muestra escribe `burp` y cuatro
BackSpace, veinte veces: **160 teclas**, `xdotool --delay 30`, más 200 ms para completar trabajo.
CPU de proceso de `/proc/PID/stat`, incluidos los hilos; resolución del kernel: 10 ms.
Tres repeticiones por versión y escala, antes/después próximos en el tiempo, sin compilar ni
renderizar ejemplos durante las muestras. CPU sin trazador ni logs de render.

| Escala | Xvfb antes (ms) | Xvfb después (ms) | Cambio | Barra antes (ms) | Barra después (ms) |
|---|---:|---:|---:|---:|---:|
| 1× | 93.3 | 80.0 | −14.3% | 550.0 | 540.0 |
| 1.6× | 136.7 | 103.3 | −24.4% | 730.0 | 666.7 |

CPU de la barra por tecla: 3.44→3.38 ms a 1× y 4.56→4.17 ms a 1.6×.
La diferencia de Xvfb a 1× es pequeña en términos absolutos; no implica que se reproduzca la
misma mejora porcentual en la VM. Las series exploratorias de cinco repeticiones y las
repeticiones adicionales quedan en `target/bench/`; no se mezclan variantes descartadas con
el resultado final.

Muestras individuales, en ms de CPU por las 160 teclas:

| Escala y versión | Xvfb | Barra |
|---|---|---|
| 1× antes | 90, 100, 90 | 570, 550, 530 |
| 1× después | 70, 90, 80 | 550, 520, 550 |
| 1.6× antes | 140, 140, 130 | 750, 730, 710 |
| 1.6× después | 90, 100, 120 | 690, 660, 650 |

Datos finales: `target/bench/typing-verified-{before,after-fast-paint}-{1,1.6}/results.json`
y `typing-verified-cpu-summary.json`. El binario base se reconstruyó de un archivo de HEAD
con sus fuentes temporales actualizadas antes de compilar; coincide byte a byte con el
binario guardado antes de los cambios.

## Qué llega al servidor

Diagnóstico separado a 1.6×, mismo patrón de 160 teclas. `x11_wire_trace.py` usa un proxy Unix
que preserva los lotes recibidos, registra solicitudes de la conexión de render y observa
XDamage del launcher y del overlay de picom. Sus cifras de CPU no se usan en la tabla.

| Durante el tecleo | Antes | Después |
|---|---:|---:|
| ShmPutImage | 289 | 4000 |
| Píxeles subidos | 45,361,059 | 15,581,400 |
| Bytes de píxeles copiados por SHM | 181.44 MB | 62.33 MB |
| Barreras GetInputFocus | 289 | 280 |
| Píxeles de daño recompuesto por picom | 45,361,059 | 45,361,040 |
| ConfigureWindow / ChangeProperty / Shape / ClearArea | 0 | 0 |
| Subidas de ventana completa | 0 | 0 |

**65.7% menos píxeles subidos**. La suma de áreas cuenta cada operación, no píxeles únicos.
Picom xrender sigue recomponiendo cajas grandes: las regiones pequeñas ahorran copia de
imagen, pero no reducen de forma equivalente el área que recompone ese backend.

La ventana mide 998×1014. Todo el daño de escritura queda en coordenadas locales
`x=[86,912), y=[143,916)`,
fuera de los márgenes exteriores de sombra. En coordenadas del overlay, sus límites son
x=867..1693, y=436..1209. La primera subida de la primera tecla es **15×23 píxeles** en ambas
versiones; no había una subida completa que corregir en ese punto. La apertura sí necesita
inicializar toda la superficie. Sólo aparece un GetProperty inicial para el teclado, no uno
por frame. No hay clears X11, cambios de geometría ni de regiones de entrada por tecla.

El input tiene daño conservador de 707×84 a 1.6×; una lista que cambia mucho puede dañar
848×730. La base promovía cambios de estructura o más del 40% de área al viewport entero.
La versión nueva compara subárboles correspondientes y evita que añadir/quitar una descripción
desplace todas las huellas siguientes. Los contenedores sin pintura no invalidan descendientes
sólo porque cambia su extensión. Las posiciones y huellas locales mantienen fuera del daño
las filas que siguen iguales en la misma posición. Al superar cuatro regiones se usa la caja
de los cambios, para limitar recorridos repetidos de los fondos.

**Daño, rasterización y subida son decisiones distintas.** Para cambios de más del 40% del
canvas se pinta el canvas completo sin máscara: resultó más barato que enmascarar fondos
grandes con tiny-skia. Esto evita la regresión de CPU de la barra de los ensayos iniciales.
La conversión/comparación y la subida siguen restringidas al daño calculado y a los píxeles
que realmente cambiaron. Un repintado completo del cliente no manda un ClearArea al servidor.

Las subidas usan tiles de 128×32 con límites ajustados a los píxeles diferentes; se unen cuando
el hueco añadido cuesta como máximo 128 píxeles. Mediana de una región por frame, máximo 41
en este caso. Las regiones no son tiras del ancho completo de la ventana. El buffer se
convierte antes de emitir las solicitudes y una sola barrera protege todo el lote SHM antes
de volver a modificarlo; Expose conserva la misma protección.

Con `AYLUR_NO_SHM=1`, la traza registra 4000 PutImage sobre los mismos 15,581,400 píxeles,
sin ShmPutImage ni barreras SHM. Se empaquetan rectángulos parciales; la división en tiras
sólo es necesaria si un rectángulo supera el límite de petición del servidor. El replay de
servidor y el borrado de píxeles se verifican con ambos transportes.

El blink de 530 ms se rearma al editar: desaparecen los nueve frames de blink de la ráfaga
base (289→280 lotes), y vuelve en reposo. No se añade demora artificial al teclado: el loop
ya drena eventos disponibles y conserva el último valor editado para no perder letras entre
paints. El ensayo de espera de 4 ms se descartó porque agrupar buscador y lista aumentaba el
área recompuesta por picom de aproximadamente 45 a 64 millones de píxeles.

## Reproducción

Desde `shell/`, después de compilar; no ejecutar compilaciones simultáneas:

```sh
cargo build --release -j6
cargo build --release --examples -j6
cargo test -j6

AYLUR_BENCH_BINARY=target/bench/typing-final-binaries/before \
AYLUR_BENCH_TYPING_ONLY=1 AYLUR_BENCH_PICOM=1 AYLUR_BENCH_RUNS=3 \
AYLUR_BENCH_SCALE=1 python tools/bench_round2.py repeat-before-1

AYLUR_BENCH_TYPING_ONLY=1 AYLUR_BENCH_PICOM=1 AYLUR_BENCH_RUNS=3 \
AYLUR_BENCH_SCALE=1 python tools/bench_round2.py repeat-after-1
# Repetir ambas órdenes con AYLUR_BENCH_SCALE=1.6 y nombres de salida nuevos.

AYLUR_X11_TRACE=1 AYLUR_BENCH_WIRE_TRACE=1 \
AYLUR_BENCH_TYPING_ONLY=1 AYLUR_BENCH_PICOM=1 AYLUR_BENCH_SCALE=1.6 \
python tools/bench_round2.py repeat-trace
```

`AYLUR_X11_TRACE` registra por frame daño calculado, número/área de uploads y cada rectángulo,
modo SHM/PutImage y configuración de geometría. `full` se refiere a `full_upload`, no a la
selección de rasterización sin máscara. `AYLUR_UPLOAD_BBOX=1` permite comparar una sola caja;
`AYLUR_UPLOAD_TILE_WIDTH` permite ensayar anchos de tile (16..1024, predeterminado 128).
No usar estas trazas para comparar CPU. Los logs finales están en
`typing-done-trace-before/` y `typing-verified-trace-{after,plain}/`.

## Archivos y validación

- `src/ui/damage.rs`: comparación estructural por hijos, geometría de contenedores y pruebas
  de filas eliminadas, intercambiadas, sin descripción y lista vacía a ambas escalas.
- `src/ui/hash.rs`: separar estructura del hash global de la huella de pintura local.
- `src/ui/x11.rs`: tiles, lote/barrera SHM, blink, edición retenida, ruta sin máscara para
  cambios grandes, trazas y pruebas de replay/borrado/ráfagas de teclado.
- `tools/bench_round2.py`: modo exclusivo de escritura, escala, picom y repeticiones;
  `tools/x11_wire_trace.py`: solicitudes X11 y XDamage, sin utilizar el display del usuario.

Validaciones: release y todos los ejemplos sin warnings; `cargo test` (76 tests de biblioteca,
4 de integración; diez ignorados por defecto). Tres pruebas aisladas adicionales: ráfaga de
edición y Expose con SHM y PutImage. La prueba dinámica de daño compara píxeles retenidos
con un render completo, incluidos cambios de estructura de la lista, a 1× y 1.6×.
`round2_parity`: **56 PNG idénticos byte a byte, diferencia máxima de canal 0**, contra
`target/parity-typing-before/` a ambas escalas y posiciones de barra.

SHA-256 de los ejecutables medidos:

- `before`: `3c25797a7a7c70af777bda36f672975c6cabcf4340591455a6426c41cf47e2c3`

- `after-fast-paint`: `f06f48f32c04fe278b4756a579601a7fa4930185f22ba91b25a002393d36d125`

Build release final (`target/release/aylur-shell`): `5c39ab36818749bf6c862bb18755a78af38bc40438460d6d3b109bf111bceb8b`.
