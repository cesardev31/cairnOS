#!/bin/sh
set -eu
test "$(id -u)" -eq 0
test "$(cat /proc/sys/kernel/randomize_va_space)" -eq 2
test "$(cat /proc/sys/kernel/kptr_restrict)" -eq 2
test "$(cat /proc/sys/kernel/dmesg_restrict)" -eq 1
test "$(cat /proc/sys/kernel/yama/ptrace_scope)" -eq 1
test "$(cat /proc/sys/fs/protected_symlinks)" -eq 1
test "$(stat -c %a /etc/shadow)" = 600
test "$(stat -c %u /etc/shadow)" -eq 0
test "$(stat -c %u /usr/bin/zsh)" -eq 0
test "$(stat -c %a /home/cairn)" = 700
test "$(stat -c %u /home/cairn)" -eq 1000
# Únicos setuid: sudo y, con escritorio, el montaje FUSE; de root y sin escritura para nadie más.
for setuid in $(find /usr -perm /6000); do
    case $setuid in /usr/bin/sudo|/usr/bin/fusermount3) ;; *) exit 1 ;; esac
    test "$(stat -c %a:%u:%g "$setuid")" = 4755:0:0
done
test -u /usr/bin/sudo
test "$(stat -c %a:%u:%g /run)" = 755:0:0
for attempt in $(seq 1 100); do
    test -e /run/network.ready && break
    sleep 0.1
done
test -e /run/network.ready
for unit in logd kernel-log dhcp timesync; do
    pid=$(cat "/run/cairn/$unit.pid")
    test -d "/proc/$pid"
    test "$(awk '/^NoNewPrivs:/ {print $2}' "/proc/$pid/status")" -eq 1
    case "$unit" in
        logd) expected=0000000000000000;;
        kernel-log) expected=0000000400000000;;
        dhcp) expected=0000000000003400;;
        timesync) expected=0000000002000000;;
    esac
    test "$(awk '/^CapEff:/ {print $2}' "/proc/$pid/status")" = "$expected"
    test "$(awk '/^Max file size/ {print $4}' "/proc/$pid/limits")" -eq 1048576
done
test "$(awk -F: '$1=="root" {print $2}' /etc/shadow)" = '!'
awk '$2=="/sys" {if ($4 !~ /(^|,)ro(,|$)/) exit 1; found=1} END {if (!found) exit 1}' /proc/mounts
pid=$(cat /run/cairn/logd.pid)
test "$(awk '/^CapEff:/ {print $2}' "/proc/$pid/status")" = 0000000000000000
kill -TERM "$pid"
for attempt in $(seq 1 100); do
    next=$(cat /run/cairn/logd.pid)
    test "$next" = "$pid" || break
    sleep 0.1
done
test "$next" != "$pid"
for attempt in $(seq 1 100); do
    test -e /run/network.ready && break
    sleep 0.1
done
test -e /run/network.ready
test -s /etc/resolv.conf
year=$(date -u +%Y)
for attempt in $(seq 1 120); do
    year=$(date -u +%Y)
    test "$year" -ge 2026 && break
    sleep 0.5
done
test "$year" -ge 2026
# La hora la fijó cairn-timesync y quedó en el registro.
for attempt in $(seq 1 100); do
    grep -q 'cairn-timesync: hora sincronizada con' /var/log/messages && break
    sleep 0.2
done
grep -q 'cairn-timesync: hora sincronizada con' /var/log/messages
# Diagnóstico de red con iproute2: dirección IPv4 y ruta por defecto en la interfaz de DHCP.
interface=$(cat /run/network.ready)
ip -4 addr show dev "$interface" | grep -q 'inet '
ip route show default | grep -q "dev $interface"
ss -tan >/dev/null
printf 'cairn-timesync synchronized\n' > /run/ntp.synced
chmod 0444 /run/ntp.synced
# El registro recibe mensajes tras reiniciarse, con el uid real del remitente,
# y los mensajes del kernel. Un usuario no puede leerlo.
for attempt in $(seq 1 50); do
    test -S /dev/log && break
    sleep 0.1
done
logger -t cairn-check 'CAIRN_PRIVILEGED_LOG_OK'
for attempt in $(seq 1 50); do
    grep -q 'uid=0\] cairn-check: CAIRN_PRIVILEGED_LOG_OK' /var/log/messages && break
    sleep 0.1
done
grep -q 'uid=0\] cairn-check: CAIRN_PRIVILEGED_LOG_OK' /var/log/messages
grep -q ' kern\.[a-z]*.* kernel: Linux version' /var/log/messages
test "$(stat -c %a /var/log/messages)" = 640
if grep -q 'CAIRN_USER_LOG_OK' /var/log/messages; then
    # Arranque de verificación: el mensaje del usuario del arranque anterior persiste.
    grep -q 'uid=1000\] cairn-user: CAIRN_USER_LOG_OK' /var/log/messages
    printf 'CAIRN_USER_LOG_PERSISTED\n'
fi
printf 'CAIRN_PRIVILEGED_OK\n'
