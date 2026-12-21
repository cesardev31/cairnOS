#!/bin/sh
set -eu
# La instalación del paquete no habilita acceso remoto.
test -f /etc/cairn/ssh.enabled || exit 0
test -x /usr/sbin/sshd || exit 0
mkdir -p /var/empty/sshd
chmod 755 /var/empty /var/empty/sshd
/usr/bin/ssh-keygen -A
/usr/sbin/sshd -t
exec /usr/sbin/sshd -D -e
