#!/bin/sh
# bluetoothd espera al bus del sistema, que arranca a la vez.
set -eu
tries=0
while ! test -S /run/dbus/system_bus_socket; do
    tries=$((tries + 1))
    test "$tries" -lt 150
    sleep 0.1
done
mkdir -p /var/lib/bluetooth
chmod 700 /var/lib/bluetooth
printf 'CAIRN_BLUETOOTH_STARTING\n'
exec /usr/lib/bluetooth/bluetoothd --nodetach
