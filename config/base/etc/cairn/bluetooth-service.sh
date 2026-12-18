#!/bin/sh
# Bluetooth: lo trae el paquete cairn-bluetooth (también a los equipos ya instalados).
set -eu
# Los adaptadores cargan su firmware al arrancar el controlador, antes de que esté
# la raíz: se vuelven a enlazar ahora que /usr/lib/firmware se puede leer.
for device in /sys/bus/usb/drivers/btusb/*:*; do
    if test -e "$device"; then
        printf '%s' "${device##*/}" > /sys/bus/usb/drivers/btusb/unbind 2>/dev/null || :
        printf '%s' "${device##*/}" > /sys/bus/usb/drivers/btusb/bind 2>/dev/null || :
    fi
done
# bluetoothd espera al bus del sistema, que arranca a la vez.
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
