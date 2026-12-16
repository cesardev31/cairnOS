#!/bin/sh
# Instala programas con `cairn` desde internet y los usa, como una persona.
# sudo ya recuerda la sesión: lo autentica antes el banco de pruebas.
set -eu
test "$(id -u)" -eq 1000
. /etc/profile
before=$(sha256sum /usr/bin/* /usr/lib/*.so* 2>/dev/null | sha256sum)
cairn install git
test "$(command -v git)" = "$HOME/.local/state/cairn/programs/current/bin/git"
git --version
test "$(stat -c %u:%a /nix/store)" = 0:755
echo CAIRN_PROGRAMS_INSTALL_OK
work=$(mktemp -d)
cd "$work"
git init -q -b main prueba
cd prueba
git config user.name Prueba
git config user.email prueba@cairn.invalid
echo hola > archivo
git add archivo
git commit -qm 'Primer commit'
test "$(git log --format=%s)" = 'Primer commit'
cd "$work"
git clone -q --depth 1 https://github.com/cesardev31/cairnOS.git clon
test -f clon/AGENTS.md
echo CAIRN_PROGRAMS_GIT_OK
cairn install htop ripgrep neovim python
rg --version | head -n 1
nvim --version | head -n 1
python3 -c 'import ssl, sqlite3; print("python", ssl.OPENSSL_VERSION)'
TERM=xterm-256color htop --version
cairn list
echo CAIRN_PROGRAMS_MORE_OK
if cairn install spotify; then exit 1; fi
if cairn install no-existe-este-programa; then exit 1; fi
if touch /nix/store/intruso 2>/dev/null; then exit 1; fi
cairn rollback
if command -v rg; then exit 1; fi
git --version
echo CAIRN_PROGRAMS_ROLLBACK_OK
du -sh /nix/store
cairn clean
du -sh /nix/store
git --version
cairn remove git
cairn clean
test -z "$(ls /nix/store)"
echo CAIRN_PROGRAMS_CLEAN_OK
test "$before" = "$(sha256sum /usr/bin/* /usr/lib/*.so* 2>/dev/null | sha256sum)"
echo CAIRN_PROGRAMS_SYSTEM_UNTOUCHED
