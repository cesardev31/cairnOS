#!/bin/sh
set -eu
bb=/usr/bin/busybox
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
test -z "$("$bb" find /usr -perm /6000)"
for attempt in $(seq 1 100); do
    test -e /run/network.ready && break
    sleep 0.1
done
test -e /run/network.ready
for unit in syslogd klogd dhcp ntpd; do
    pid=$(cat "/run/cairn/$unit.pid")
    test -d "/proc/$pid"
    test "$("$bb" awk '/^NoNewPrivs:/ {print $2}' "/proc/$pid/status")" -eq 1
    case "$unit" in
        syslogd) expected=0000000000000000;;
        klogd) expected=0000000400000000;;
        dhcp) expected=0000000000003000;;
        ntpd) expected=0000000002000000;;
    esac
    test "$("$bb" awk '/^CapEff:/ {print $2}' "/proc/$pid/status")" = "$expected"
    test "$("$bb" awk '/^Max file size/ {print $4}' "/proc/$pid/limits")" -eq 1048576
done
test "$("$bb" awk -F: '$1=="root" {print $2}' /etc/shadow)" = '!'
"$bb" awk '$2=="/sys" {if ($4 !~ /(^|,)ro(,|$)/) exit 1; found=1} END {if (!found) exit 1}' /proc/mounts
pid=$(cat /run/cairn/syslogd.pid)
test "$("$bb" awk '/^CapEff:/ {print $2}' "/proc/$pid/status")" = 0000000000000000
"$bb" kill -TERM "$pid"
for attempt in $(seq 1 100); do
    next=$(cat /run/cairn/syslogd.pid)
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
printf 'ntpd synchronized\n' > /run/ntp.synced
chmod 0444 /run/ntp.synced
"$bb" logger -t cairn-check 'CAIRN_PRIVILEGED_LOG_OK'
printf 'CAIRN_PRIVILEGED_OK\n'
