#!/bin/sh
# Docker como lo usa una persona: lo instala con `cairn`, lo usa sin sudo ni
# cerrar sesión, con red y puertos, y al quitarlo su servicio se para.
# sudo ya recuerda la sesión: lo autentica antes el banco de pruebas.
set -eu
test "$(id -u)" -eq 1000
. /etc/profile
test "$(stat -fc %T /sys/fs/cgroup)" = cgroup2fs
grep -qw memory /sys/fs/cgroup/cgroup.controllers
echo CAIRN_CONTAINERS_CGROUPS_OK
cairn install docker | tee /tmp/install.txt
grep -q 'El servicio de docker está en marcha' /tmp/install.txt
test "$(stat -c %U:%G /var/run/docker.sock)" = root:wheel
cairn-services --status | grep -qx 'docker en-marcha'
echo CAIRN_CONTAINERS_SERVICE_OK
docker version --format '{{.Server.Version}}'
docker info --format '{{.CgroupVersion}} {{.Driver}}' | tee /tmp/info.txt
grep -qx '2 overlay.*' /tmp/info.txt || grep -qx '2 overlayfs' /tmp/info.txt
docker run --rm busybox:1.37 echo CAIRN_CONTAINERS_"RUN_OK"
# Red hacia fuera desde el contenedor (puente, NAT y DNS).
docker run --rm busybox:1.37 wget -q -O /dev/null http://example.com
echo CAIRN_CONTAINERS_NETWORK_OK
# Puerto publicado en el equipo.
docker run -d --name web -p 8080:80 busybox:1.37 sh -c 'echo hola-contenedor > /www && httpd -f -p 80 -h /' >/dev/null
for _ in $(seq 20); do
    if curl -fs http://127.0.0.1:8080/www 2>/dev/null | grep -q hola-contenedor; then break; fi
    sleep 0.5
done
curl -fs http://127.0.0.1:8080/www | grep -q hola-contenedor
docker rm -f web >/dev/null
echo CAIRN_CONTAINERS_PORT_OK
# sudo dentro del contenedor necesita poder ganar privilegios (sin NoNewPrivs).
docker run --rm --user 1000 busybox:1.37 sh -c 'grep -q "^NoNewPrivs:.0" /proc/self/status'
echo CAIRN_CONTAINERS_PRIVILEGES_OK
# Límites de memoria e intercambio; dockerd vive en su propio grupo de control.
if docker info 2>&1 | grep -q 'No swap limit support'; then exit 1; fi
docker run --rm --memory 64m --memory-swap 64m --pids-limit 50 busybox:1.37 \
    sh -c 'test "$(cat /sys/fs/cgroup/memory.max)" = 67108864 && test "$(cat /sys/fs/cgroup/pids.max)" = 50'
test -n "$(cat /sys/fs/cgroup/cairn-docker/cgroup.procs)"
echo CAIRN_CONTAINERS_LIMITS_OK
cairn remove docker | tee /tmp/remove.txt
grep -q 'Servicio de docker parado' /tmp/remove.txt
cairn-services --status | grep -qx 'docker apagado'
test ! -S /var/run/docker.sock || ! docker version >/dev/null 2>&1
test -z "$(cat /sys/fs/cgroup/cairn-docker/cgroup.procs)"
echo CAIRN_CONTAINERS_REMOVE_OK
