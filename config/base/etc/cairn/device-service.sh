#!/bin/sh
set -eu
/usr/sbin/udevd --resolve-names=early --children-max=4 &
daemon=$!
trap 'kill "$daemon" 2>/dev/null || :; wait "$daemon" 2>/dev/null || :' EXIT
trap 'exit 0' TERM INT
tries=0
while ! test -S /run/udev/control; do
    kill -0 "$daemon"
    tries=$((tries + 1))
    test "$tries" -lt 100
    sleep 0.1
done
/usr/bin/udevadm trigger --type=subsystems --action=add
/usr/bin/udevadm trigger --type=devices --action=add
/usr/bin/udevadm settle --timeout=15
# Los controladores arrancan antes que la raíz, donde está el firmware: a los que
# se quedaron sin él (el Wi-Fi, por ejemplo) se les da otra oportunidad.
for device in /sys/bus/pci/devices/* /sys/bus/usb/devices/*:*; do
    if test -e "$device" && ! test -e "$device/driver"; then
        bus=${device#/sys/bus/}
        printf '%s' "${device##*/}" > "/sys/bus/${bus%%/*}/drivers_probe" 2>/dev/null || :
    fi
done
# Los adaptadores Bluetooth cargan su firmware al arrancar el controlador, antes
# de la raíz: se vuelven a enlazar para que lo encuentren.
for device in /sys/bus/usb/drivers/btusb/*:*; do
    if test -e "$device"; then
        printf '%s' "${device##*/}" > /sys/bus/usb/drivers/btusb/unbind 2>/dev/null || :
        printf '%s' "${device##*/}" > /sys/bus/usb/drivers/btusb/bind 2>/dev/null || :
    fi
done
printf 'CAIRN_DEVICES_READY\n'
wait "$daemon"
