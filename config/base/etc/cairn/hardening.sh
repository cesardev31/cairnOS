#!/bin/sh
set -eu
set_value() {
    if test -e "$1"; then printf '%s\n' "$2" > "$1"; fi
}
set_value /proc/sys/kernel/randomize_va_space 2
set_value /proc/sys/kernel/kptr_restrict 2
set_value /proc/sys/kernel/dmesg_restrict 1
set_value /proc/sys/kernel/yama/ptrace_scope 1
set_value /proc/sys/fs/suid_dumpable 0
set_value /proc/sys/fs/protected_hardlinks 1
set_value /proc/sys/fs/protected_symlinks 1
set_value /proc/sys/fs/protected_fifos 2
set_value /proc/sys/fs/protected_regular 2
set_value /proc/sys/net/ipv4/tcp_syncookies 1
for conf in /proc/sys/net/ipv4/conf/*; do
    scope=${conf##*/}
    set_value "/proc/sys/net/ipv4/conf/$scope/accept_redirects" 0
    set_value "/proc/sys/net/ipv4/conf/$scope/accept_source_route" 0
    set_value "/proc/sys/net/ipv4/conf/$scope/rp_filter" 1
done
mkdir -p /run/user/1000
chmod 0755 /run/user
chown 1000:1000 /run/user/1000
chmod 0700 /run/user/1000
# Directorio de la pantalla de inicio (cuenta cairn-greeter).
mkdir -p /run/user/960
chown 960:960 /run/user/960
chmod 0700 /run/user/960
printf 'CAIRN_HARDENING_READY\n'
