# Contenedores (Docker)

Docker se instala como cualquier programa de terminal y funciona al momento:

```sh
cairn install docker
docker run --rm -it debian
```

## Cómo funciona

- **Núcleo.** Grupos de control v2 con los controladores de CPU, memoria (y
  swap), E/S, pids, cpuset y dispositivos. Este último usa programas BPF, que
  solo root puede cargar (`BPF_UNPRIV_DEFAULT_OFF`). También trae veth, el puente
  con filtrado y nftables con la capa de compatibilidad de iptables:
  `iptables-nft`, el que trae Nixpkgs. Las tablas heredadas de iptables-legacy
  no se compilan. IPv6 y TUN (VPN) entran en el mismo cambio.
- **Arranque.** `cairn-init` monta cgroup2 en `/sys/fs/cgroup` (nosuid, nodev,
  noexec, `nsdelegate`). Si fallara, el sistema arranca igual y lo indica con
  `CAIRN_CGROUP_MOUNT_FAILED`.
- **Servicio.** `cairn-services` (unidad `services` del init) es el gestor de
  servicios opcionales:
  - Arranca `dockerd` cuando alguna cuenta del grupo `wheel` tiene Docker en su
    perfil de `cairn`.
  - Ejecuta el paquete de `/nix/store`, de root y registrado en `/nix/cairn`,
    nunca un archivo de la cuenta.
  - Si dockerd cae, lo relanza con espera creciente. Tras 6 fallos seguidos lo
    deja hasta el próximo cambio de programas.
  - dockerd corre con root completo: no lleva NoNewPrivs, porque `sudo` tiene
    que funcionar dentro de los contenedores. Tiene `umask 022` y su registro en
    `/var/log/cairn/docker.log`.
  - El socket es `/var/run/docker.sock`, del grupo `wheel`: usa Docker quien ya
    puede ser root con `sudo`.
  - El estado de ejecución va a `/run/docker`, en memoria. `/var/run` es una
    carpeta del disco, y un pid viejo tras reiniciar confundiría a dockerd.
- **Aviso.** Después de instalar, quitar, actualizar o deshacer, `cairn` pide al
  gestor que vuelva a mirar (`/run/cairn-services.sock`) y cuenta el resultado:
  - «El servicio de docker está en marcha.»
  - «Servicio de docker parado.»
  - Si la cuenta no es administradora, que hace falta una.

Estado y recarga a mano:

```sh
cairn-services --status
cairn-services --reload
```

## Prueba

`python3 scripts/testbed_containers.py` arranca una copia del sistema en la
máquina de prueba con internet. La cuenta ejecuta
`tests/guest/containers-user.sh`, que:

1. Comprueba cgroup2.
2. Instala Docker con `cairn` y verifica que el servicio queda en marcha y que el
   socket es `root:wheel`.
3. Corre `busybox` descargado de Docker Hub.
4. Sale a internet desde el contenedor.
5. Publica un puerto y lo lee desde el equipo.
6. Comprueba que el contenedor no hereda NoNewPrivs.
7. Quita Docker y verifica que el servicio se para.

Resultados en `testbed.json` (con los avisos de dockerd) y `testbed.log`.

Avisos de dockerd que se aceptan:

- **IPSEC.** Son las reglas de las redes cifradas de Swarm.
- **`nft`.** Es la herramienta del modo nftables, que es opcional; se usa
  iptables-nft.
- **fsverity.** Es opcional.
- **`broken pipe` de containerd.** Sale al apagar.
- **Migración de configuración de containerd.** Es el formato por defecto que trae su paquete.
