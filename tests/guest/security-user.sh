#!/bin/sh
set -eu
bb=/usr/bin/busybox
test "$(id -u)" -eq 1000
test "$(id -g)" -eq 1000
test "$HOME" = /home/cairn
test ! -r /etc/shadow
if (printf 'x' > /etc/cairn/forbidden) 2>/dev/null; then exit 1; fi
if "$bb" mount -t tmpfs none /mnt 2>/dev/null; then exit 1; fi
test "$("$bb" awk '/^CapEff:/ {print $2}' /proc/self/status)" = 0000000000000000
test "$("$bb" awk '/^NoNewPrivs:/ {print $2}' /proc/self/status)" -eq 1
test "$(ulimit -u)" -eq 256
test -n "$('/usr/bin/zsh' -c 'print -r -- $ZSH_VERSION')"
test "$(sh -c 'printf sh-ok')" = sh-ok
/usr/bin/network-check
test "$(cat /run/ntp.synced)" = 'ntpd synchronized'
test "$(date -u +%Y)" -ge 2026
printf 'CAIRN_NTP_SYNC_OK utc=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
"$bb" logger -t cairn-user 'CAIRN_USER_LOG_OK'
if test "$1" = seed; then
    printf 'persistente\n' > "$HOME/persistence-proof"
else
    test "$(cat "$HOME/persistence-proof")" = persistente
fi
printf 'CAIRN_USER_SECURITY_OK\n'
