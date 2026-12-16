#!/bin/sh
set -eu
test "$(id -u)" -eq 1000
test "$(id -g)" -eq 1000
test "$HOME" = /home/cairn
test ! -r /etc/shadow
if (printf 'x' > /etc/cairn/forbidden) 2>/dev/null; then exit 1; fi
if mount -t tmpfs none /mnt 2>/dev/null; then exit 1; fi
test "$(awk '/^CapEff:/ {print $2}' /proc/self/status)" = 0000000000000000
# La sesión puede elevar solo con sudo (setuid): sin NoNewPrivs, pero sin
# capacidades ni más programas setuid que el montaje FUSE.
test "$(awk '/^NoNewPrivs:/ {print $2}' /proc/self/status)" -eq 0
for setuid in $(find /usr -perm /6000); do
    case $setuid in /usr/bin/sudo|/usr/bin/fusermount3) ;; *) exit 1 ;; esac
done
test "$(ulimit -u)" -eq 8192
test -n "$('/usr/bin/zsh' -c 'print -r -- $ZSH_VERSION')"
test "$(sh -c 'printf sh-ok')" = sh-ok
/usr/bin/network-check
test "$(cat /run/ntp.synced)" = 'cairn-timesync synchronized'
test "$(date -u +%Y)" -ge 2026
printf 'CAIRN_NTP_SYNC_OK utc=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
logger -t cairn-user 'CAIRN_USER_LOG_OK'
test ! -r /var/log/messages
if test "$1" = seed; then
    printf 'persistente\n' > "$HOME/persistence-proof"
else
    test "$(cat "$HOME/persistence-proof")" = persistente
fi
printf 'CAIRN_USER_SECURITY_OK\n'
