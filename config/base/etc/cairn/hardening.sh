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
for scope in all default eth0; do
    set_value "/proc/sys/net/ipv4/conf/$scope/accept_redirects" 0
    set_value "/proc/sys/net/ipv4/conf/$scope/accept_source_route" 0
    set_value "/proc/sys/net/ipv4/conf/$scope/rp_filter" 1
done
printf 'CAIRN_HARDENING_READY\n'
