# PATH de las terminales

`/etc/zsh/zshenv` y `/etc/profile` fijan este orden:

1. Los programas instalados con `cairn`.
2. Los del sistema (`/usr/bin`, `/bin`).
3. Los que vienen de un archivo descargado (`~/.local/share/cairn/bin`).
4. Las carpetas donde se instalan solas herramientas de desarrollo: `~/.local/bin`, `~/.bun/bin`, `~/.cargo/bin`, `~/.deno/bin` y `~/go/bin`.

Las carpetas del punto 4 están en el PATH aunque todavía no existan. Antes, instalar bun con `curl … | bash` añadía su carpeta a `~/.zshrc`, y la terminal abierta seguía diciendo `command not found` hasta abrir otra. Ahora la carpeta ya estaba en el PATH, y zsh busca en el PATH las órdenes que no conoce, así que lo recién instalado se encuentra al momento.

Van después de las del sistema: nada descargado puede suplantar una orden de CairnOS.

## Equipos ya instalados

Las dos líneas no tienen dueño en pacman. `cairn-desktop.install` (`user_paths`) cambia la línea vieja por la nueva solo si sigue exactamente igual, y lo hace de golpe (rename).

## Prueba (2026-12-21)

- `user_paths` sobre copias: cambió `profile` y `zshenv`, y no tocó un archivo distinto ni uno que no existe.
- En el PC, una carpeta añadida al PATH antes de existir: `nada` → no encontrada; se crea `nada` en esa carpeta → `funciona sin abrir otra terminal`, en la misma zsh.
