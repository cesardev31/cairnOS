# Sesión: bloqueo y reapertura de ventanas

## Bloqueo

- **Cuándo**: tras el tiempo de inactividad elegido en Ajustes → Privacidad y seguridad → Sesión (5 minutos de inicio; 0 lo desactiva), con Super + L, al cambiar de usuario y **siempre antes de suspender**. También al despertar: si el reloj de arranque avanzó más que el monótono, el equipo estuvo dormido.
- **Qué hace el compositor** (`crates/cairn-compositor/src/wayland/lock.rs`): quita el foco de teclado y puntero, no entrega entrada a ningún cliente, no dibuja sus superficies (solo el fondo y la tarjeta de contraseña), detiene los avisos de cuadro y rechaza las capturas de pantalla mientras dura.
- **Contraseña**: se comprueba fuera del hilo gráfico con `/usr/lib/cairn/cairn-lock-auth`. Es setuid root, como `unix_chkpwd`. Solo comprueba la cuenta de su uid real, entre 1000 y 59999, y no lee argumentos ni entorno. Todos los intentos del equipo pasan de uno en uno por `/run/cairn-lock-auth.lock`, y cada fallo espera 2 s. El compositor solo lo usa si es de root, setuid y nadie más puede escribirlo.
- **Antes de suspender**: `cairn-power` pide `lock-ready` a cada sesión por el socket abstracto `cairn-session-lock-UID`. Comprueba por `SO_PEERCRED` que responde el dueño de la sesión, y el compositor solo acepta peticiones de root. El compositor contesta `ok` cuando todas las pantallas presentaron un cuadro del bloqueo, o cuando están apagadas. Si una sesión con login activo no responde en 4 s, **no se suspende**.
- La hibernación no está disponible en este kernel. Lo que hay es suspensión, y queda cubierta.

## Reapertura

- Interruptor en Ajustes → Privacidad y seguridad → Sesión, apagado de inicio.
- El compositor guarda, como mucho una vez por segundo y fuera del hilo gráfico, el app-id, el escritorio, la posición, el tamaño y el estado de cada ventana. Lo escribe en `~/.local/state/cairn/session.windows` (0600), con un máximo de 32 ventanas. Nunca guarda órdenes, títulos ni contenido. Al cerrar la sesión, reiniciar o apagar hace un guardado final.
- Al entrar, el shell abre las apps de una en una: espera la ventana (8 s como máximo) y deja 750 ms entre una y otra. Si la CPU va por encima del 75 % espera, pero nunca más de 10 s por app. No vuelve a lanzar una app que ya recuperó sus ventanas por su cuenta. Cada app recupera sus propios documentos si lo admite.

## Evidencia

`tests.log` y `results.json`. Las pruebas de `lock.rs` necesitan enlazar contra el sysroot; en un equipo sin el contenedor de construcción se comprueba el tipado con `cargo check`.

## Aspecto de la pantalla de bloqueo

El bloqueo dibuja la misma escena que la pantalla de inicio (`cairn_shell::greeter`):
el fondo desenfocado, el reloj, la foto de Ajustes (`~/.config/cairn/avatar.png`) y el
nombre visible de la cuenta. No muestra el apagado ni otras cuentas, y el pie dice
«Sesión bloqueada». La contraseña sigue en el compositor; la escena solo recibe cuántos
puntos dibujar. Muestra: `lock-screen.png` (generada por la prueba
`la_pantalla_de_bloqueo_usa_la_escena_del_inicio_sin_apagado` con `CAIRN_LOCK_PREVIEW`).

La tecla o el clic que despierta el equipo se descarta durante un segundo, para que no
entre en la contraseña.
