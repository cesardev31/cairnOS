# Steam

Steam se instala desde Flathub (`com.valvesoftware.Steam`), tanto con
`cairn install steam` y la tienda como con el `.deb` oficial de Valve:

```
cairn install ~/Descargas/steam.deb
Steam se instala desde Flathub: su paquete .deb no funciona fuera de Ubuntu.
```

## Por qué no el `.deb`

El cliente de Valve se vuelve a lanzar dentro de su propio contenedor
(pressure-vessel / Steam Runtime) y le pasa las bibliotecas gráficas del
anfitrión. En CairnOS esas bibliotecas son de Nixpkgs, y su cargador busca el
índice de bibliotecas en una ruta del almacén que dentro del contenedor no
existe: Steam termina con «Failed to load steamui.so». La versión de Flathub trae
su propio runtime y sus controladores, y no depende de eso.

Si ya instalaste el `.deb` antes, `cairn` te recuerda quitar esa copia con
`cairn remove steam-launcher`.

## OpenGL en el servidor X11

Steam solo habla X11 y dibuja con GLX. `cairn` les da a las apps X11 un servidor
propio (xwayland-satellite, que arranca Xwayland). Ese servidor corre fuera del
encierro de la app y ahora recibe las rutas del Mesa de Nixpkgs
(`/nix/graphics`); sin ellas Xwayland arrancaba sin GLX y Steam moría con
`src/surface_linux.cpp (2004) : Fatal assert` tras «GLX is not present».

En la máquina de prueba la GPU no tiene 3D, así que Xwayland dibuja por
software; en un equipo real usa la GPU.

## Requisitos del sistema

- `/dev/shm` y `/dev/mqueue` montados por `cairn-init` (Steam los usa para
  compartir memoria entre sus procesos).

## Prueba

```
./scripts/in_builder.sh python3 scripts/build_boot.py initramfs
make test-steam
```

Necesita internet: descarga el `.deb` de Valve y Steam de Flathub. Resultado en
`steam.json`, la sesión en `steam.log` y la ventana de inicio de sesión de Steam
en `steam.png`.
