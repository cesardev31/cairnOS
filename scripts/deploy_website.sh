#!/bin/sh
# Publica solo archivos estáticos con la sesión de cf auth login.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
node --check website/app.js
cf deploy website --dry-run
python3 - <<'PY'
from pathlib import Path
import json
config = Path('.cloudflare/output/v1/workers/default/worker.config.json')
value = json.loads(config.read_text())
value['name'] = 'cairnos'
config.write_text(json.dumps(value))
PY
exec cf deploy --prebuilt
