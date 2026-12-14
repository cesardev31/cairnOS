#!/bin/sh
set -eu
printf 'CAIRN_SMOKE_START\n'
test "$(uname -r)" = '7.3.8-cairn'
test -r /proc/cmdline
test -d /sys/bus/virtio/devices
test -c /dev/ttyS0
test -b /dev/vda
test -c /dev/hwrng
test -e /sys/class/net/eth0
test -d /run
test -x /init
test "$(cairn-bootstrap-check)" = 'CairnOS libc=2.42'
cpus=0
while read -r key rest; do
    case "$key" in cpu[0-9]*) cpus=$((cpus + 1));; esac
done < /proc/stat
test "$cpus" -eq 4
memory=0
while read -r key value unit; do
    case "$key" in MemTotal:) memory=$value;; esac
done < /proc/meminfo
test "$memory" -gt 3800000
test "$memory" -lt 4300000
mkdir /tmp/cairn-smoke
printf 'cairn\n' > /tmp/cairn-smoke/a
cp /tmp/cairn-smoke/a /tmp/cairn-smoke/b
test "$(cat /tmp/cairn-smoke/b)" = cairn
test "$(seq 1 3 | wc -l)" -eq 3
rm -r /tmp/cairn-smoke
printf 'Kernel: '; uname -r
printf 'CPU: %s; MemTotal: %s KiB\n' "$cpus" "$memory"
printf 'Virtio: '; ls /sys/bus/virtio/devices
printf 'CAIRN_SMOKE_OK\n'
