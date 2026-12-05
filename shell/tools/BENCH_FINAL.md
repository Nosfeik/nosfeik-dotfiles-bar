# Benchmark final contra eww

Mismo harness que el primer benchmark (`shell/target/bench/scripts/bench.sh`, no versionado), misma VM Kali
(VirtualBox, 4 vCPU), Xvfb aislado con i3 y picom. Builds de `main` compilados dentro de la VM; la columna final es `f5d094b` (ronda de tecleo, `PERF_TYPING.md`).
eww ya no arranca en la VM (el instalador quitó su config), así que su columna es la del primer benchmark,
medido en la misma VM con el mismo harness.

| Métrica | eww + bar-daemon | Rust inicial 1x | Rust antes de la ronda de tecleo 1x | Rust final 1x | Rust final 1.6x |
|---|---:|---:|---:|---:|---:|
| CPU en reposo, stack | 0.140 % | 0.064 % | 0.044 % | 0.032 % | 0.036 % |
| RSS en reposo | 115.0 MB | 22.7 MB | 24.0 MB | 23.7 MB | 24.1 MB |
| CPU stack por ciclo de popup (prom. 6) | 525 ms | 84 ms | 16.4 ms | 9.7 ms | 9.8 ms |
| CPU Xvfb por ciclo de popup | 62 ms | 29 ms | 16.8 ms | 11.1 ms | 21.3 ms |
| CPU stack por tecla en el launcher | 132 ms | 17.6 ms | 5.8 ms | 3.5 ms | 4.5 ms |
| CPU Xvfb en el tecleo (160 frames) | 0.20 s | 0.73 s | 0.65 s | 0.39 s | 0.91 s |
| CPU total por tecla (stack + Xvfb) | 133 ms | 22.2 ms | 9.9 ms | 5.9 ms | 10.2 ms |
| RSS después de popups y tecleo | 223.3 MB | 27.3 MB | 61.2 MB | 61.1 MB | 43.8 MB |

Popups a 1x, ms de CPU del stack por ciclo abrir/cerrar: calendar 10.4, quicksettings 9.4, app_launcher 22.9,
powermenu 13.7, wallpapers 31.0, clipboard 11.1. Apertura visible en 20-27 ms (mediana).

## Lo que sigue peor que eww

La CPU de Xvfb al teclear: 0.39 s contra 0.20 s a 1x. eww dibuja con cairo/xlib del lado del servidor;
aylur-shell rasteriza en el cliente y sube por MIT-SHM solo los tiles que cambiaron. Son ~2.4 ms de copia por
tecla en un servidor X por software dentro de una VM. Contando el proceso de la barra, cada tecla cuesta unas 22
veces menos que con eww.

El RSS después de usar los popups sube por las cachés de iconos y miniaturas (launcher y wallpapers); se recortan
al cerrar el popup y siguen muy por debajo de eww.
