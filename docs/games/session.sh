#!/usr/bin/bash
# Lo que la sesión de una persona puede usar para los juegos de Windows, en una máquina de
# prueba: entra con `cairn-login` y ejecuta el ejemplo `session_limits` como su cuenta.
# Uso: session.sh CARPETA_DE_BINARIOS EJEMPLO — KERNEL=<vmlinuz> prueba otro kernel.
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); extra=$(mktemp -d); mkdir $extra/test
  cp "$1/cairn-login" "${2:?falta el ejemplo compilado}" $extra/test/; chmod 755 $extra/test/*
  STEPS=$here/session.sh EXTRA=$extra bash $here/../desktop/fullscreen/run.sh "$1"; code=$?; rm -r $extra; exit $code
fi
# Las carpetas de la imagen nacen cerradas a otras cuentas.
ask 'sh chmod 755 / /test /home; ls -l /dev/ntsync; echo exec /test/session_limits | /test/cairn-login -f cesar'
