# Acciones de los iconos de la bandeja

La isla derecha usa StatusNotifierItem. El clic primario envía `Activate` sin
bloquear el dibujo y restaura una ventana existente de la app identificada por
su Id o nombre de icono. Esto cubre apps que aceptan Activate sin enfocar una
ventana. No se lanza una segunda instancia como respaldo: si no hay ventana,
la app debe restaurarse mediante el protocolo de su indicador.

El clic derecho sobre un indicador envía `ContextMenu(x,y)`, en vez de caer en
el menú genérico del escritorio. Si publica `ItemIsMenu=true`, el clic primario
también usa ContextMenu. Una llamada Activate fallida conserva el respaldo de
ContextMenu. Los indicadores internos de descargas mantienen sus acciones.

Prueba de integración: un indicador real de prueba en un bus D-Bus privado
registra el icono, publica píxeles y tooltip, recibe Activate y ContextMenu con
sus coordenadas y desaparece al desconectar. También se comprueba el envío de
ContextMenu al pulsar un elemento marcado como ItemIsMenu.

```sh
dbus-run-session --config-file="$PWD/build/indicator-test/session.conf" -- cargo test -p cairn-shell --features wayland-layer-shell --lib indicators::tests::indicator_lifecycle -- --ignored --nocapture
```

El bus aislado usa `<listen>unix:tmpdir=/tmp</listen>`, autenticación EXTERNAL
y permite enviar, recibir y registrar nombres a sus clientes de prueba.
En este entorno `dbus-run-session` sin configuración explícita falló porque su
configuración no contenía listen. El bus de la sesión no se cambia.

Registros en `build.log`, `actions.log` y resultados en `actions.json`.
Pendiente prueba visual con Slack y actualización del shell en ejecución.
Enviar ContextMenu no implementa un renderizador de menús dbusmenu: clientes
que solo exportan ese árbol y no muestran su menú necesitan soporte adicional.
