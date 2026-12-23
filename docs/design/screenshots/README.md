# Imágenes por idioma

README.md usa en/: renders de los componentes reales, con i18n en inglés y
datos de ejemplo. README.es.md conserva las capturas en español de los subsistemas.
No se han traducido textos sobre los píxeles ni se han generado imágenes con IA.

El ejemplo está en crates/cairn-shell/examples/readme_render.rs:

```sh
FONTCONFIG_FILE="$PWD/build/font-test/fonts.conf" cargo run -p cairn-shell --features wayland-layer-shell --example readme_render -- en docs/design/screenshots/en
```

La configuración Fontconfig de prueba lista sysroot/usr/share/fonts/cairn y
usa una caché en build/font-test/cache. No cambia las preferencias de la sesión.
Se precarga la caché de preferencias antes de aplicar el idioma para que su
lectura inicial no lo restaure a español.

En esta ejecución se compiló desde un worktree separado del commit f25f25f,
usando el mismo target-dir build/cargo, porque había cambios de traducción en
curso en el árbol principal. No se modificaron esos cambios.

Para el menú se ejecutó build/boot-menu/firmware con el menu.efi existente,
IDIOMA=en, discos EFI simulados CairnOS/CachyOS sin preferencias de idioma en
raíces de prueba y una captura PPM a los cuatro segundos. La opción --ppm del
mismo ejemplo convierte esa salida a PNG. El menú usa el idioma de la instalación
si hay una raíz con preferencias; por eso los fixtures multilingües no se usan
para esta imagen inglesa.

Todas las imágenes se inspeccionaron visualmente. Procedencia, hashes y límites
en ../readme-localization.json. Los renders no prueban un arranque físico ni
representan mediciones reales de rendimiento del equipo.
