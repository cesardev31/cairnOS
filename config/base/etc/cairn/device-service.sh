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
printf 'CAIRN_DEVICES_READY\n'
wait "$daemon"
