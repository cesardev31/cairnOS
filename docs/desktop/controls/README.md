# Centro de control, energía y privacidad

La isla derecha tiene dos botones fijos y un indicador que sale solo. Con la barra completa, los tres están junto al reloj y sus paneles se abren hacia arriba.

| Elemento | Qué hace |
| --- | --- |
| Centro de control | No molestar, modo oscuro, micrófono, brillo, volumen, salida de sonido, perfil de energía |
| Energía | Suspender, cambiar sesión, cerrar sesión, reiniciar y apagar |
| Privacidad | Naranja: micrófono. Verde: cámara. Morado: pantalla compartida. Dice qué aplicación lo usa y permite silenciar o dejar de compartir |

Solo aparece lo que el equipo tiene. Un portátil enseña brillo y batería con el tiempo restante; un equipo de escritorio, la carga del procesador y la memoria. La salida de sonido sale si hay más de una. No hay Wi-Fi ni Bluetooth porque el sistema aún no los maneja.

Cerrar sesión, reiniciar y apagar preguntan antes en una ventana centrada: Esc o un clic fuera cancelan, Intro acepta.

## Cómo funciona

- `controls.rs`: un hilo reúne el estado. `pw-dump --monitor` avisa de los cambios de PipeWire, volumen incluido, y `wpctl` solo los aplica. Leer con `wpctl` creaba un bucle: cada lectura era un aviso nuevo, y el escritorio gastaba un 30 % de 4 núcleos en reposo. Ahora gasta menos del 1 %, y un 6 % al arrastrar el volumen; la prueba `idle_is_quiet` lo vigila. Batería, brillo y red salen de `/sys`. Una cámara abierta sin pasar por PipeWire se detecta por los archivos que tienen abiertos los programas de la cuenta.
- `control_panel.rs`: qué hay en cada panel, dónde está y cómo se dibuja.
- **`cairn-power`**: servicio de root sin capacidades, en `/run/cairn-power.sock`. Cambia brillo y perfil, suspende, y pide al init reiniciar o apagar. Solo atiende a root, a la pantalla de inicio y a cuentas de personas. `cairn-power state` enseña su estado en la terminal.
- **Perfiles:** `platform_profile` del firmware y la preferencia de energía del procesador. Sin ella, Ahorro limita la frecuencia al 60 %. Se recuerda en `/var/lib/cairn/power-profile`.
- **Cambiar sesión:** `cairn-login` abre la pantalla de inicio en otra consola y deja la sesión abierta. Entrar con una cuenta que ya tiene sesión vuelve a ella. Ctrl+Alt+Fn ya no cambia de consola: llevaría a la sesión abierta de otra persona sin pedir la contraseña. La pantalla de inicio espera a que la sesión anterior suelte la tarjeta gráfica, y el cambio de consola se repite si `seatd` lo cancela al cerrar.

## Pruebas

- `cargo test -p cairn-power -p cairn-login -p cairn-shell --features cairn-shell/wayland-layer-shell`: incluye portátiles simulados con un `/sys` propio.
- `make test-controls`: con ratón y teclado en la máquina de prueba. Resultados en `controls.json`; registros y capturas en esta carpeta.

## Límites

- Brillo, batería y perfiles no se han probado en un portátil real: la máquina de prueba no los tiene.
- Suspender no se ofrece con la tarjeta gráfica virtual, que pierde la imagen: el equipo despierta con la pantalla en negro. Suspender y despertar se prueban sin esa tarjeta.
- La cámara se prueba con un archivo que hace de dispositivo. Para dejar de usarla hay que cerrar la aplicación.
- El brillo de monitores externos (DDC/CI) no se controla.
