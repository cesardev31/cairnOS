#!/bin/sh
# Bus D-Bus del sistema: lo usan bluetoothd y quien habla con él (PipeWire, el
# escritorio). dbus-daemon baja a `messagebus` en cuanto abre su socket.
set -eu
mkdir -p /run/dbus
chmod 755 /run/dbus
rm -f /run/dbus/system_bus_socket /run/dbus/pid
exec /usr/bin/dbus-daemon --system --nofork --nopidfile --nosyslog
