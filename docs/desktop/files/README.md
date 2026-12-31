# Archivos

`cairn-files` (`crates/cairn-shell/src/explorer/`) es el explorador de CairnOS, con id
`org.cairnos.Files`. Se parece al Finder de macOS, que es de donde toma las columnas, la
vista rápida con la barra espaciadora, la barra lateral y las pestañas, y cambia lo que
allí estorba. Sustituye a Thunar.

![Cuadrícula](cuadricula.png)

| En el Finder | Aquí |
| --- | --- |
| No se puede cortar y pegar archivos | Ctrl+X y Ctrl+V mueven |
| Intro cambia el nombre | Intro abre; F2 cambia el nombre, con la extensión sin marcar |
| «Reemplazar» una carpeta borra lo que tenía | Las carpetas se juntan, y el archivo reemplazado va a la papelera |
| Una duda detiene toda la copia | Se copia lo demás y se pregunta al final, con tamaño y fecha de los dos |
| Carpetas y archivos mezclados, cada carpeta con su vista | Carpetas primero y la misma vista en todas; la que se quiera distinta se marca |
| Deja `.DS_Store` por todas partes | No escribe nada en las carpetas; todo va en `~/.config/cairn/files.conf` |
| No dice cuánto pesan las carpetas | Lo calcula en segundo plano y se puede ordenar por ello |
| Esconde la ruta | Siempre visible; Ctrl+L la edita, Tab completa |
| Busca en todo el Mac | Busca en la carpeta actual y las de dentro |
| Suprimir no hace nada | Suprimir manda a la papelera; Mayús+Supr borra para siempre, preguntando |
| Casi nada se deshace | Ctrl+Z deshace copiar, mover, renombrar, borrar, crear y extraer; Ctrl+Y rehace |

## Uso

| Función | Cómo |
| --- | --- |
| Vistas | Ctrl+1 cuadrícula, Ctrl+2 lista, Ctrl+3 columnas |
| Ir atrás, adelante, arriba | Alt+flechas o los botones laterales del ratón; Retroceso sube |
| Pestañas y ventanas | Ctrl+T, Ctrl+W, Ctrl+Tab; Ctrl+N abre otra ventana; el botón central abre una carpeta en pestaña |
| Buscar | Ctrl+F; escribir sin más salta al nombre que empieza así |
| Vista rápida | Espacio: fotos, texto, y resumen de carpetas; las flechas pasan al siguiente |
| Arrastrar | En el mismo disco mueve y entre discos copia; con Ctrl siempre copia. Junto al puntero se lee qué va a pasar y a dónde. Funciona entre ventanas y con otras apps |
| Copias largas | Una tarjeta con lo copiado, la velocidad y lo que falta, con pausa y cancelar |
| Comprimidos | Doble clic extrae al lado; el menú comprime en ZIP |
| Ocultos | Ctrl+H |

En el menú contextual están además «Abrir con…» (con «Usar siempre»), «Carpeta nueva con
la selección», «Abrir Terminal aquí», «Usar como fondo de pantalla» y «Fijar en la barra
lateral».

## Cómo está hecho

| Archivo | Qué hace |
| --- | --- |
| `mod.rs` | Estado y comportamiento de la ventana |
| `draw.rs` | El dibujo |
| `ops.rs` | Copiar, mover, borrar y deshacer, en un hilo por tarea |
| `trash.rs` | Papelera de freedesktop, también la de otros discos (`.Trash-<uid>`) |
| `list.rs` | Lectura, orden, preferencias y discos |
| `workers.rs` | Miniaturas, peso de carpetas, búsqueda y vista rápida |
| `open.rs` | Con qué app se abre cada archivo |
| `bus.rs` | «Mostrar en la carpeta» (`org.freedesktop.FileManager1`); lo atiende `cairn-shell` |

- **Copias seguras.** Cada archivo se copia con un nombre temporal y se pone en su sitio al
  terminar: una copia cancelada o un corte de luz no dejan medio archivo con el nombre
  bueno. Al mover entre discos, el original se borra solo después de escribir la copia.
- **Carpetas lentas.** Se leen en otro hilo: un disco dormido no congela la ventana.
- **Miniaturas.** PNG, JPEG, GIF, WebP y BMP, en `~/.cache/thumbnails` según la
  especificación de freedesktop y respetando la orientación EXIF.
- **Comprimidos.** `/usr/lib/cairn/cairn-archive` (bsdtar): zip, tar.*, 7z, rar, cpio, cab e
  iso. Si dentro hay una sola carpeta no se anida.
- **Iconos por tipo.** El mismo dibujo que el tema Cairn: `mime-icons.png`.

## Equipos ya instalados

La actualización de `cairn-desktop` trae `cairn-files`, cambia la entrada del dock y retira
Thunar y las bibliotecas de Xfce que solo usaba él (`retire_thunar` en
`cairn-desktop.install`), porque ningún paquete era su dueño. La primera vez se conservan las
carpetas fijadas en su panel lateral. GTK3 se queda: lo usan otras apps.

## Pruebas

    cargo test -p cairn-shell --features wayland-layer-shell --lib explorer
    CAIRN_FILES_PREVIEW=/tmp cargo test … explorer::tests::vista_previa      # estas capturas
    cargo test --release … explorer::tests::tiempo_por_cuadro -- --ignored --nocapture
    docs/desktop/files/run.sh sysroot/usr/bin      # ratón y teclado contra el compositor, en una VM
    (cd scripts && python3 -m unittest test_package_desktop)      # retirada de Thunar

Resultados en `result.json`. Más capturas: `lista.png`, `columnas.png`, `menu.png`,
`choque.png`, `vista-rapida.png`, `arrastrar.png`, `papelera.png`.
