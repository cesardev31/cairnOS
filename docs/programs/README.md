# Programas: `cairn`

Las apps con ventana salen de **Flathub** (`docs/flatpak/README.md`). Esta página trata de los programas de terminal: `cairn` los instala ya compilados desde **Nixpkgs estable**. Es propio (`crates/cairn-programs`), no incluye Nix y nunca compila: si un programa no existe ya compilado, lo dice.

| Orden | Alias | Qué hace |
| --- | --- | --- |
| `cairn install git` | `instalar` | Instala |
| `cairn remove git` | `quitar` | Quita |
| `cairn search editor` | `buscar` | Busca en el catálogo |
| `cairn info git` | | Detalles |
| `cairn list` | `lista` | Instalados |
| `cairn update` | `actualizar` | Actualiza todos |
| `cairn rollback` | `deshacer` | Deshace el último cambio |
| `cairn clean` | `limpiar` | Libera espacio y olvida las versiones anteriores |

pacman queda solo para los componentes del propio CairnOS (`docs/packages/README.md`).

## Cómo funciona

- **Catálogo:** `packages.json.br` del canal estable (`CHANNEL` en `catalog.rs`), guardado un día en `~/.cache/cairn/programs`. Hydra, el servidor que compila Nixpkgs, da la ruta exacta de los binarios x86_64 de cada nombre.
- **Paquetes:** salen de `cache.nixos.org`. Cada uno vive en `/nix/store/<hash>-<nombre>` con referencias exactas a sus bibliotecas, así que no usa ni modifica las de CairnOS.
- **Perfil:** cada cuenta tiene sus programas en `~/.local/state/cairn/programs`. Cada cambio crea una versión nueva, con enlaces al almacén, y se activa con un solo `rename`. `/etc/profile` y `/etc/zsh/zshenv` ponen `current/bin` al comienzo de `PATH`.

## Aplicaciones con ventana

- Aparecen en Aplicaciones en cuanto se instalan, con su icono: `current/share` es uno de los directorios de datos de la sesión. Las de consola (htop, neovim) se abren en la Terminal.
- Los programas de Nixpkgs traen su propia libc y no pueden cargar los controladores gráficos de CairnOS. Si alguno usa OpenGL, `cairn` instala también el Mesa de Nixpkgs, lo enlaza en `/nix/graphics` y lo anuncia en `/etc/glvnd`, que las aplicaciones del sistema no leen. `cairn clean` lo retira cuando ya nadie lo usa.
- `make test-user-apps` prueba copiar y pegar en la Terminal e instala, busca, abre y quita Ghostty. Evidencia en `user-apps.json`.

## Seguridad

- La descarga corre sin privilegios. Solo la escritura en `/nix/store`, que es de root, pasa por `sudo`.
- El lado con privilegios no confía en lo descargado: vuelve a leer cada ficha, exige la firma Ed25519 de `cache.nixos.org-1` (nombre, contenido, tamaño y dependencias), descomprime como `nobody` y compara tamaño y SHA-256 al extraer. Los paquetes entran completos y después de sus dependencias.
- Se bloquean los programas que Nixpkgs marca con fallos de seguridad conocidos.
- **Límite:** la relación entre nombre y ruta llega de Hydra por HTTPS y no está firmada. Quien controlara ese servidor podría ofrecer otro paquete, aunque solo uno firmado por Nixpkgs.

## Prueba

`make test-programs` arranca una copia de la raíz con internet. Una cuenta normal instala `git`, hace un commit y clona por HTTPS; instala `htop`, `ripgrep`, `neovim` y Python; comprueba los rechazos, deshace y limpia. Al final los archivos de `/usr/bin` y `/usr/lib` tienen que ser idénticos. Evidencia en `testbed.json` y `testbed.log`.

## Pendiente

- Índice propio y firmado de nombres, para no depender de Hydra.
- El canal cambia dos veces al año y hay que subirlo en `CHANNEL`.
- `neovim` se instala desde `neovim-unwrapped`; no hay binarios de `terraform`, `claude-code` ni `firefox`.

## Herramientas de desarrollo

Las apps descargadas (.deb, .rpm, AppImage) corren encerradas: tienen una carpeta personal propia y ven solo tus carpetas (Documentos, Descargas…). Un IDE o una app de agentes así no sirve, porque no ve `git`, ni `claude`, ni tu `~/.gitconfig`.

El permiso **desarrollo** se concede a cada app desde su ficha en la tienda («Herramienta de desarrollo») o con `cairn permit APP desarrollo si`. Viene apagado y no se concede solo al instalar. Con él, la app:

- trabaja con tu carpeta personal real, incluidos los archivos ocultos;
- encuentra las órdenes de tu sesión que viven en la carpeta personal o en `/nix`: los programas de `cairn`, `~/.local/bin`, nvm…;
- recibe el agente SSH de la sesión y puede usar el llavero (`org.freedesktop.secrets`);
- recibe las fuentes de CairnOS en `/run/host/fonts`, mediante `FONTCONFIG_FILE`, sin crear nada en tu carpeta personal.

- puede ejecutar órdenes en el sistema real con `cairn host ORDEN…`, como `flatpak-spawn --host`. Por ejemplo, `cairn host tail /var/log/messages` o `cairn host ls -l /usr/lib/cairn`. `cairn run` sigue fuera del encierro y la ejecuta con tu cuenta y el entorno de la sesión. Le pasa la entrada y la salida de quien la pidió, y la detiene si este se va. No da más privilegios que los de tu cuenta: `sudo` sigue pidiendo contraseña y una terminal.

Por sí misma, sin la pasarela, la app no ve `/usr` del sistema, sus procesos ni los demás servicios del bus. Evidencia en `development-tools.json` y `development-tools.log`: Orca, con y sin el permiso.

## Orca: cerrojos entre ejecuciones y reinicios

El lanzador de la app `orca-ide` comprueba su `~/.config/orca/orcad.lock` desde
el sistema real, antes de crear el contenedor. El PID y el namespace que Orca
ve dentro no son los de la siguiente ejecución: un bloqueo huérfano podía
impedir abrirla incluso después de volver a iniciar sesión.

`cairn` comprueba el UID, el arranque y los namespaces vivos de la cuenta.
Conserva los bloqueos activos. Si confirma que el contenedor ya no existe,
aparta el archivo como `orcad.lock.stale-cairn-*`, sin borrar su contenido.
Mientras arranca la app registra la identidad del bloqueo observado en
`~/.local/share/cairn/data/orca/orca-lock-owner.json`, con permisos 0600 y
sincronización a disco. Ese registro permite reconocerlo después de reiniciar;
la UUID de la raíz instalada sirve como identidad estable en los equipos de
CairnOS que todavía no tienen `/etc/machine-id`.

No se modifican los binarios de Orca ni se elimina el aislamiento de PID.
Los bloqueos desconocidos, de otro equipo, de otro usuario o sustituidos por
otra ejecución se conservan. Sin una identidad estable del equipo solo se
pueden recuperar los del arranque actual.

Ocho pruebas cubren namespace vivo y muerto, cambio de arranque, otro equipo,
cambio de propietario, formatos desconocidos y enlaces simbólicos. La batería
completa de `cairn` pasa 44 pruebas (una de X11 real queda ignorada). En el
equipo se abrió Orca con el nuevo lanzador y se comprobó que el registro
persistente coincide con su bloqueo nuevo. Resultados y límites en
[orca-startup.json](orca-startup.json) y [orca-startup-tests.log](orca-startup-tests.log).
El reinicio se simuló cambiando el boot_id del árbol proc de prueba; falta
repetirlo tras un reinicio físico con el paquete instalado.

## Python y los juegos de Windows

CairnOS no trae Python; quien lo necesita lo instala con `cairn install python3` y queda en
su perfil. Algunos programas lo buscan en `/usr/bin` de todas formas, así que
`/usr/bin/python3` es un enlace a `cairn` (`crates/cairn-programs/src/windows.rs`), que pasa
la orden al Python de la cuenta.

Uno de esos programas es Proton. Lanzadores como Nexus lo ejecutan directamente con
`PATH=/usr/bin:/bin`, y fallaba con «Proton exited during prefix initialization (exit status:
127)». Tampoco bastaba con Python: Proton necesita bibliotecas de 32 bits aunque el juego sea
de 64. Su `toolmanifest.vdf` pide el entorno de Steam, y `cairn` se lo da:

- Usa el de la app de Steam de Flathub (`cairn install com.valvesoftware.Steam`), que se
  actualiza con ella: sistema base, bibliotecas de 32 bits y Mesa de 64 y 32.
- `/usr` es el de ese entorno. La carpeta personal, los discos, `/tmp`, los mandos y los
  procesos son los del equipo, porque el lanzador vigila al juego y habla con él por ahí.
- Si no hay servidor X11 en la sesión, arranca el compartido, como con las apps de Flathub.
- Si el lanzador entrega el programa como un archivo que tiene abierto (un enlace a
  `/proc/<pid>/fd/<n>`; Nexus lo hace con los instaladores de Microsoft), se pasa su ruta de
  verdad, o su contenido si ya no está en el disco. El entorno es otro espacio de usuarios y
  desde él el kernel no deja seguir esos enlaces: el instalador «terminaba sin registrar» nada.

Resultados en `windows-games.json`.
