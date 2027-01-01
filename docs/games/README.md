# Biblioteca de juegos

La app **Juegos** (`cairn-games`, `crates/cairn-shell/src/games/`) junta los juegos de todas las tiendas. También salen en Súper+Espacio y en la caja de apps, y el Dock reconoce sus ventanas.

![Juegos en la máquina de prueba, con imágenes de relleno](juegos.png)

En la cabecera, **Modo consola** los enseña a pantalla completa: ver [consola.md](consola.md).

## De qué juego es una ventana

El Dock y el Modo juego lo saben por el nombre de la ventana (`app_id`):

- Juegos de Windows en Steam: `steam_app_<id>`.
- Juegos para Linux en Steam: el nombre de su programa (Metro Last Light Redux es `metro`). Al mirar la biblioteca se apuntan los programas ELF de la carpeta del juego, sin las bibliotecas ni los que se llamen como una app instalada.
- Nexus Launcher: todos llegan como `steam_app_0`; el Dock los distingue por el título.

## De dónde salen

| Origen | Qué se lee | Cómo se abre |
| --- | --- | --- |
| Steam | `libraryfolders.vdf`, `appmanifest_*.acf`, `shortcuts.vdf` y las imágenes que ya descargó | `steam -silent steam://rungameid/<id>` |
| Epic Games (launcher para Linux) | `com.epicgames.eglv2/installations.jsonl` y `cache/prod/catalog-cache.json` | `com.epicgames.launcher://apps/<namespace>:<item>:<artefacto>?action=launch` |
| Xbox (Nexus Launcher) | `rust-install-*.json` y el `MicrosoftGame.config` del juego | `Nexus --launch-game <id>` |
| Flathub y otros | entradas de escritorio de la categoría `Game` | su `Exec` |

- No se leen credenciales ni archivos de cuenta. `library.json` guarda solo nombre, orden de lanzamiento, carpeta, tamaño y fecha.
- Las portadas de Epic se bajan una vez de los servidores de Epic (solo `https` y sus dominios), porque su launcher solo guarda la dirección.
- El formato de Epic es interno y no está documentado. Se tomó de [Playnite #4448](https://github.com/JosefNemec/Playnite/issues/4448), [ProtonUp-Qt](https://github.com/DavidoTek/ProtonUp-Qt/blob/main/pupgui2/epicutil.py) y [Lutris #7065](https://github.com/lutris/lutris/pull/7065). Lo que no se entiende se salta.

## Juego o programa

1. Manda la persona: clic derecho en la caja de apps, **Mover a…** Juegos o cualquier otra categoría; **No es un juego** en la app Juegos (`~/.config/cairn/games.conf`); o el botón **+** de Juegos.
2. Es un juego lo que instaló una tienda de juegos, menos sus herramientas (Proton, Steam Linux Runtime), los complementos y los motores.
3. Lo es también una app de la categoría `Game`, salvo tiendas, lanzadores y emuladores.

## Sin frenar el escritorio

Los juegos suelen estar en un disco mecánico que puede estar dormido. `cairn-games --scan` busca en un proceso aparte y deja la lista y las imágenes reducidas en `~/.cache/cairn/games`; el shell y la app solo leen esa copia. Al abrir la caja de apps se compara una huella de fechas y se busca de nuevo solo si algo cambió.

`cairn-games --list` escribe la biblioteca en JSON, una línea por juego.

## Pruebas

- `cargo test -p cairn-shell --features wayland-layer-shell games`: cuentas de mentira con las tres tiendas.
- `CAIRN_GAMES_PREVIEW=<carpeta> CAIRN_GAMES_HOME=$HOME` guarda la ventana con los juegos de la cuenta.
- `docs/games/run.sh sysroot/usr/bin`: el escritorio entero en la máquina de prueba. Resultado en `result.json`.

## Lo que necesitan los juegos de Windows

- **`/dev/ntsync`** (`CONFIG_NTSYNC`): Windows deja esperar a varios hilos y avisos a la vez con
  reglas que Linux no tiene. Sin él, Proton las imita con `futex` o preguntando a un proceso
  aparte. Con él las resuelve el kernel. Lo usa Proton 11 si existe; no hay que activarlo.
- **Archivos abiertos**: una cuenta empieza con 1024 y un programa puede subir hasta 524 288
  (`allow_more` en `cairn-login`). Antes no podía pasar de 1024. No se empieza más arriba porque
  los programas que usan `select` fallan por encima.

Prueba: [session.sh](session.sh) entra con `cairn-login` y ejecuta el ejemplo
`session_limits`, que abre 20 000 archivos y hace esperar a un hilo con NTSYNC. Resultado:
[session.json](session.json). Cuánto se nota en un juego se mide con el
[modo juego](../desktop/README.md#modo-juego).
