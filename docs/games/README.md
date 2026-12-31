# Biblioteca de juegos

La app **Juegos** (`cairn-games`, `crates/cairn-shell/src/games/`) junta los juegos de todas las tiendas. También salen en Súper+Espacio y en la caja de apps, y el Dock reconoce sus ventanas.

![Juegos en la máquina de prueba, con imágenes de relleno](juegos.png)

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
