# Web pública de CairnOS

Fuentes estáticas en `website/`. GitHub Pages está configurado para desplegar
mediante `.github/workflows/website.yml` al cambiar la web en main. Dirección:
https://cesardev31.github.io/cairnOS/.

Incluye presentación, captura real, buscador de comandos y descargas desde la
release usb-live. La API elige cairnos.iso si existe, o la imagen USB comprimida
realmente publicada. Sin JavaScript o sin API conserva el enlace de esa imagen.
La ISO no está publicada ni disponible en images en esta sesión. El sitio no
alberga imágenes de sistema ni promete que la descarga actual sea una ISO.

Comprobaciones: referencias locales y anclas HTML válidas; `node --check
website/app.js`; release consultada con gh; manifiesto en validation.json.
No se realizó prueba visual en navegador.

El despliegue no llegó a iniciarse: GitHub informa de un bloqueo de la cuenta
por facturación. La dirección devuelve 404. Resolver la incidencia en la cuenta
y ejecutar el workflow «Publicar web de CairnOS» desde Actions. No hace falta
reconstruir CairnOS para publicar esta web.
