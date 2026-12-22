# Web pública de CairnOS

Publicada en https://cairnos.cesadev.workers.dev mediante Cloudflare CLI,
como archivos estáticos en Workers. Sin funciones, bindings ni servidor propio.
La sesión se inicia con `cf auth login`; para publicar cambios:

```sh
sh scripts/deploy_website.sh
```

El script comprueba la sintaxis, prepara los assets con `cf deploy website
--dry-run`, fija el nombre cairnos y publica con `cf deploy --prebuilt`.
La salida local `.cloudflare/` está excluida de Git. No guardar tokens.
La web está en `website/`; las descargas del sistema permanecen en Releases.

La prueba pública y la versión desplegada están en cloudflare-deployment.json:
HTTP 200 y coincidencia de hashes con los archivos locales para HTML, CSS,
JavaScript, logotipo y captura. Falta revisión visual en navegador.

La web selecciona la ISO si existe en usb-live, o la imagen USB comprimida
publicada. La release usb-live ofrece cairnos.iso y cairnos.iso.sha256. La portada enlaza directamente a la ISO, también sin JavaScript.
GitHub Pages fue descartado tras un bloqueo por facturación; su workflow
permanece disponible solo para ejecución manual. La propuesta anterior de
Cloudflare Pages se sustituyó por Workers estáticos, compatible con cf auth.
