#!/bin/sh
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
IMAGE=cairnos-builder:debian-trixie
mkdir -p "$ROOT/build/cargo-home"
docker build --quiet --platform linux/amd64 -f "$ROOT/Dockerfile.builder" -t "$IMAGE" "$ROOT"
run_as_root=0
if [ "${1:-}" = --root ]; then
  run_as_root=1
  shift
fi
if [ "$#" -eq 1 ] && [ "$1" = /bin/sh ]; then
  exec docker run --rm --platform linux/amd64 --interactive --tty --memory 10g --cpus 4 \
    --user "$(id -u):$(id -g)" -e CARGO_HOME="$ROOT/build/cargo-home" -v "$ROOT:$ROOT" -w "$ROOT" "$IMAGE" /bin/sh
fi
if [ "$run_as_root" -eq 1 ]; then
  status=0
  docker run --rm --platform linux/amd64 --memory 10g --cpus 4 --user 0 \
    -v "$ROOT:$ROOT" -w "$ROOT" "$IMAGE" "$@" || status=$?
  for path in build/bootstrap/validation docs/bootstrap/validation.json \
    docs/bootstrap/linker-trace.txt docs/bootstrap/header-search.txt \
    sysroot/usr/bin/cairn-bootstrap-check; do
    if [ -e "$ROOT/$path" ]; then
      docker run --rm --platform linux/amd64 --memory 10g --cpus 4 --user 0 \
        -v "$ROOT:$ROOT" -w "$ROOT" "$IMAGE" chown -R "$(id -u):$(id -g)" "$path"
    fi
  done
  exit "$status"
fi
exec docker run --rm --platform linux/amd64 --memory 10g --cpus 4 --user "$(id -u):$(id -g)" -e CARGO_HOME="$ROOT/build/cargo-home" \
  -v "$ROOT:$ROOT" -w "$ROOT" "$IMAGE" "$@"
