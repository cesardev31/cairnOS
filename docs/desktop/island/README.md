# Recorte de texto en la isla

El contenido de las pestañas se dibuja durante cada cuadro de la transición.
`desktop_render::fit` recortaba los títulos y cuerpos demasiado largos quitando
una letra y midiendo todo el prefijo restante hasta que cupiera. Con un aviso
largo el trabajo crecía de forma cuadrática; también afectaba a las otras vistas
que usan este mismo recorte.

Se busca ahora el prefijo mediante búsqueda binaria sobre límites UTF-8.
Se conservan el texto completo si cabe y la elipsis cuando se recorta. Para
10 000 caracteres y un ancho de 40 caracteres, el medidor de la prueba pasa de
9 962 llamadas a un máximo de 16. La prueba incluye acentos y emoji.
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
