# Recorte de texto en la isla

El contenido de las pestañas se dibuja durante cada cuadro de la transición.
`desktop_render::fit` recortaba los títulos y cuerpos demasiado largos quitando
una letra y midiendo todo el prefijo restante hasta que cupiera. Con un aviso
largo el trabajo crecía de forma cuadrática; también afectaba a las otras vistas
que usan este mismo recorte.

Se busca ahora el prefijo mediante búsqueda binaria sobre límites UTF-8.
Se conservan el texto completo si cabe y la elipsis cuando se recorta. Para
10 000 caracteres y un ancho de 40 caracteres, el medidor de la prueba pasa de
9 962 llamadas a 14 (un máximo de 16). La prueba incluye acentos y emoji.
Es una medida de coste del algoritmo, no una medición de FPS del portátil.

Validación:

```sh
cargo test -p cairn-shell --lib long_notice_fitting_uses_logarithmic_measurements
cargo test -p cairn-shell --lib desktop_render::tests
```

Los registros y el resultado estructurado se guardan en esta carpeta.
Pendiente comprobar la fluidez en la sesión gráfica con el shell reconstruido:
este cambio no demuestra por sí solo que todas las pausas entre pestañas tengan
la misma causa. Los lienzos intermedios y el reescalado de iconos siguen siendo
posibles costes a perfilar si persiste el problema.

## Glifos de notificaciones

El rasterizador usaba solo Onest y Bricolage Grotesque. FreeType devuelve el
glifo .notdef cuando falta un carácter, sin marcar la carga como error. Ahora
se comprueba `FT_Get_Char_Index` y se usa Noto Emoji cuando la fuente principal
no contiene el carácter. El mismo respaldo se usa al medir y dibujar.

Noto Emoji es la fuente variable monocroma OFL-1.1 de Google Fonts, fijada a
la misma revisión que las otras fuentes. `scripts/build_fonts.py` verifica
SHA-256/SHA-512 y licencia e instala las fuentes en sysroot. El paquete del
escritorio entrega la nueva fuente y su licencia a las instalaciones existentes.
No se incorpora Noto Color Emoji ni se promete composición de secuencias ZWJ,
modificadores o banderas: este cambio cubre glifos individuales monocromos.

La caché comparte los bitmaps con `Arc` en vez de copiar todos sus píxeles en
cada consulta de anchura o dibujo. La prueba real de FreeType comprueba píxeles
para 🚀 y 🔔, igualdad entre anchura medida y dibujada, ausencia del cohete en
Onest y reutilización de la misma asignación en la caché.

```sh
python3 scripts/build_fonts.py
FONTCONFIG_FILE="$PWD/build/font-test/fonts.conf" cargo test -p cairn-shell --features fonts --lib text::tests -- --nocapture
```

El archivo de configuración de prueba solo lista
`sysroot/usr/share/fonts/cairn` y usa `build/font-test/cache` para la caché.
Los datos de fuentes verificadas y sus licencias están en `docs/fonts/`.
