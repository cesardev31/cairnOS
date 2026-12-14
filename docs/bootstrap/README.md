# Fase 1 — bootstrap independiente

Estado: fase 1 completada para el bootstrap C inicial. No hay aún un sistema arrancable; la imagen de kernel y el primer arranque corresponden a fase 2.

## Resultado verificado

Binutils 2.45, GCC cruzado 15.2.0, cabeceras Linux 7.3.8, glibc 2.42, Bash 5.3 y Coreutils 9.8 construidos e instalados en las rutas del proyecto. /bin/sh apunta al Bash construido. La raíz incorpora os-release, metadatos de fuentes y textos de licencia.

La auditoría de 449 archivos ELF pasó: dependencias disponibles dentro del sysroot e intérpretes propios. Los únicos RUNPATH aceptados son relativos a $ORIGIN, necesarios para bibliotecas hermanas de los módulos gconv; no son rutas a bibliotecas del host. La búsqueda de cabeceras y la traza de enlace del programa de prueba solo usan la toolchain y el sysroot propios para bibliotecas y objetos de inicio.

La ejecución en namespace de usuario y chroot produjo `CairnOS libc=2.42` y `SYSROOT_SMOKE_OK`. Se probaron shell, creación de directorios, lectura, copia, movimiento, borrado y una tubería seq/wc. validation.json conserva el informe. sysroot-manifest.json registra hashes y enlaces del árbol instalado; build-report.json conserva etapas y consumo. El sysroot ocupa aproximadamente 84 MiB.

No se instalaron paquetes del host ni se usó sudo. Rust todavía no se compiló. Se conservaron fuentes comprimidas, objetos y logs para reconstrucción y diagnóstico.

## Alcance

Toolchain cruzada C, cabeceras Linux, glibc y utilidades iniciales construidas desde fuentes upstream. Las herramientas del host sirven para el bootstrap; el resultado objetivo enlaza con bibliotecas del sysroot y libgcc estática propia. No se copian binarios de CachyOS al sistema objetivo. Un compilador nativo del invitado y la reconstrucción de componentes con él quedan para una ampliación posterior; no son equivalentes al cross-compilador actual.

El bootstrap inicial usa libgcc estática y no incluye libgcc_s compartida ni libstdc++. Antes de integrar binarios Rust con std/unwinding o aplicaciones C++ habrá que construir los runtimes que requieran; un PID 1 Rust sin std puede evitar esa dependencia. No se ha validado aún cancelación de hilos ni unwinding. Esta fase entrega la base C inicial, no una toolchain nativa completa del futuro escritorio.

Kernel fijado: Linux 7.3.8, verificado mediante releases.json de kernel.org al iniciar esta fase. Aquí solo se instalan cabeceras de API; la imagen de kernel se construirá en fase 2. Las demás versiones son una selección fijada para el bootstrap, no una promesa de usar la última versión de cada paquete.

## Comandos y rutas

```sh
make sources
make bootstrap
make verify-bootstrap
```

- config/bootstrap-sources.json: versiones, URLs y licencias orientativas.
- downloads/: archivos originales y firmas.
- docs/bootstrap/sources.lock.json: SHA-256 y huellas de firmantes verificados.
- build/bootstrap/: fuentes extraídas, objetos, logs y marcas de etapas completadas.
- build/toolchain/: compilador cruzado x86_64-cairn-linux-gnu y Binutils; ejecutables para el host.
- sysroot/: bibliotecas, cabeceras, shell y utilidades del futuro sistema.
- docs/bootstrap/licenses/: textos de licencia conservados de las fuentes.

Las recetas están en scripts/bootstrap.py. Una etapa fallida conserva su directorio y logs; una etapa completada se omite en la siguiente ejecución. Si se cambian recetas o versiones, revisar e invalidar explícitamente las marcas afectadas antes de reconstruir. Todavía no hay un motor de dependencias que lo haga automáticamente.

Se usan cuatro trabajos, optimización O2 y símbolos desactivados para reducir tamaño. Se verifica un mínimo de 20 GiB libres antes de cada etapa; el presupuesto de 40 GiB aún no es una cuota del sistema de archivos.

El host usa GCC 16.2.1. Para construir GCC 15.2.0 se fija `CXX='g++ -std=gnu++17'`; esto permite que libcody seleccione C++11 mediante su propio configure. Poner el estándar en CXXFLAGS impediría esa selección. Los dos intentos iniciales fallidos quedan registrados en logs, y sus objetos se eliminaron antes de reconstruir con la receta corregida.

glibc se configuró con CXX=false porque aún no existe un compilador/runtime C++ objetivo. Así se evita que detecte g++ del host para los auxiliares C++ de pruebas; el intento anterior falló antes de instalar por falta de libstdc++ y libgcc_s objetivo.

## Verificación de procedencia

Antes de extraer cada paquete se verifica su firma OpenPGP y después se fija su SHA-256. GNU usa el keyring publicado por GNU vía HTTPS. La clave de Greg Kroah-Hartman se obtiene del WKD de kernel.org y se fija su huella primaria 647F28654894E3BD457199BE38DBBDC86092693E. Es un bootstrap de confianza mediante HTTPS/TOFU; no equivale a una verificación presencial de identidad. El directorio GnuPG es propio del proyecto.

Las firmas de Linux se verifican contra el tar descomprimido; el archivo comprimido conserva su propio SHA-256. El SHA se usa para reconstrucciones posteriores, no como sustituto de la firma.

Las etiquetas de licencia resumen las principales licencias de cada proyecto; los textos originales son la referencia. No se afirma que esto sea todavía un inventario completo de todas las licencias por archivo ni una imagen lista para distribución.

## Validación implementada

Compilar un programa con el compilador cruzado; auditar rutas de cabeceras y objetos de enlace; inspeccionar intérpretes ELF, NEEDED y RPATH de los archivos ELF objetivo; ejecutar shell, libc y utilidades en un chroot dentro de un namespace de usuario sin privilegios. El root del invitado no monta bibliotecas del host.

Esto verifica funcionalidad e independencia del enlace de esta base. No se ejecutan las suites upstream completas ni se afirma reproducibilidad bit a bit. La imagen arrancable, firmware, servicios, zsh y el escritorio pertenecen a fases posteriores.

## Referencias

- https://www.linuxfromscratch.org/lfs/view/12.4/chapter05/binutils-pass1.html
- https://www.linuxfromscratch.org/lfs/view/12.4/chapter05/gcc-pass1.html
- https://www.linuxfromscratch.org/lfs/view/12.4/chapter05/glibc.html
- https://www.kernel.org/signature.html

Las recetas se adaptaron a rutas del proyecto, C únicamente y una raíz usr unificada. LFS se usa como documentación de construcción; no se usa una distribución precompilada como base.
