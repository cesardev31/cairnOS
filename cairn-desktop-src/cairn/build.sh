set -e
mkdir -p dist
npx esbuild src/App.jsx --bundle --minify --jsx=automatic --define:process.env.NODE_ENV='"production"' --target=es2020 --outfile=dist/app.js --log-level=warning
npx tailwindcss -c tailwind.config.js -i src/styles.css -o dist/styles.css --minify 2>/dev/null
node -e '
const fs=require("fs");const css=fs.readFileSync("dist/styles.css","utf8");
fs.writeFileSync("dist/index.html",`<!DOCTYPE html>
<html lang="es">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Cairn Desktop Onboarding</title>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Bricolage+Grotesque:opsz,wght@12..96,500..800&family=Onest:wght@400..700&display=swap" rel="stylesheet">
<style>${css}</style>
</head>
<body>
<div id="root"></div>
<script src="app.js"></script>
</body>
</html>
`);'
ls -la dist
