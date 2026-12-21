# Web pública de CairnOS

Fuentes estáticas en `website/`. Destino elegido: Cloudflare Pages con subida
directa, sin compilación ni GitHub Actions. El nombre solicitado del proyecto
es cairnos; la dirección definitiva la devuelve Cloudflare al publicar.

Incluye presentación, captura real, buscador de comandos y descargas desde la
release usb-live. La API elige cairnos.iso si existe, o la imagen USB comprimida
publicada. Sin JavaScript o sin API conserva el enlace de esa imagen.
La ISO no está publicada ni disponible en images en esta sesión. El sitio no
alberga imágenes de sistema ni promete que la descarga actual sea una ISO.

## Primera publicación

```sh
npx --yes wrangler@4 login
npx --yes wrangler@4 pages project create cairnos --production-branch main
sh scripts/deploy_website.sh
```

El inicio de sesión se realiza en el navegador mediante Cloudflare OAuth;
no guardar claves ni tokens en el repositorio. Si el nombre está ocupado,
elegir otro al crear el proyecto y actualizar el script con ese nombre.
Para próximas publicaciones basta con ejecutar deploy_website.sh.
También puede subirse el contenido de website/ desde la opción Direct Upload
del panel de Cloudflare Pages; index.html debe estar en la raíz de la subida.

## Evidencia

Referencias locales y anclas HTML comprobadas; `node --check website/app.js`;
release consultada con gh. No se realizó prueba visual en navegador.
El estado de publicación está en validation.json; preparar los archivos no
significa que la web esté publicada.

GitHub Pages quedó configurado, pero su despliegue fue bloqueado por una
incidencia de facturación de la cuenta. El workflow se conserva para uso manual,
sin lanzarlo al modificar la web. Su dirección devolvía 404.

Referencia: https://developers.cloudflare.com/pages/get-started/direct-upload/
