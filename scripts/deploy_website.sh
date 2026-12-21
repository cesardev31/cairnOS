#!/bin/sh
# Sube solo la web estática; las imágenes de sistema permanecen en Releases.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
node --check website/app.js
exec npx --yes wrangler@4 pages deploy website --project-name cairnos --branch main
