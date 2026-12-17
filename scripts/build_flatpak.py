"""Construye Flatpak por usuario sobre las bibliotecas del escritorio y pacman."""
from pathlib import Path
import hashlib
import json
import os
import shutil

import build_graphics as graphics

from bootstrap import TARGET, SYSROOT
from build_installer_tools import SOURCE


def e2p():
    """Biblioteca de atributos de ext4 para OSTree, sin instalar otras herramientas."""
    import tarfile
    archive = graphics.DOWNLOADS / Path(SOURCE["url"]).name
    graphics.download(SOURCE["url"], archive)
    if graphics.digest(archive) != SOURCE["sha256"]:
        raise RuntimeError("Hash incorrecto de e2fsprogs")
    source = graphics.WORK / "sources" / ("e2fsprogs-" + SOURCE["version"])
    obj = graphics.WORK / "objects/e2p"
    obj.mkdir(parents=True, exist_ok=True)
    if not source.exists():
        with tarfile.open(archive) as tar:
            tar.extractall(source.parent, filter="data")
    env = graphics.target_env()
    env["CFLAGS"] = "-O2 -fPIC"
    def run(cmd):
        graphics.run(cmd, obj, "e2p", env)
    if not (obj / "Makefile").exists():
        run([source / "configure", "--prefix=/usr", f"--host={TARGET}", "--disable-elf-shlibs",
             "--disable-nls", "--disable-fuse2fs", "--disable-uuidd", "--disable-e2initrd-helper"])
    run(["make", "-j4", "libs"])
    run(["make", "-C", "lib/e2p", f"DESTDIR={SYSROOT}", "install"])
    headers = SYSROOT / "usr/include/ext2fs"
    headers.mkdir(exist_ok=True)
    for folder in (source, obj):
        for header in (folder / "lib/ext2fs").glob("*.h"):
            (headers / header.name).unlink(missing_ok=True)
            shutil.copy2(header, headers)


def appstream(package):
    """Biblioteca y CLI de AppStream, que Flatpak usa para leer el índice de Flathub.

    Su archivo empieza por `./` y trae enlaces absolutos rotos para sus pruebas, así
    que no pasa por la receta común. Se omiten documentación, pruebas y los metadatos
    del CLI: exigen herramientas que no hacen falta para usarla.
    """
    import tarfile
    stamp = graphics.WORK / "appstream.complete"
    recipe = hashlib.sha256(json.dumps(package, sort_keys=True).encode() + Path(__file__).read_bytes()).hexdigest()
    if stamp.exists() and stamp.read_text().strip() == recipe:
        return
    archive = graphics.DOWNLOADS / package["archive"]
    if graphics.digest(archive) != package["sha256"]:
        raise RuntimeError("Hash incorrecto de AppStream")
    source = graphics.WORK / "sources" / ("AppStream-" + package["version"])
    shutil.rmtree(source, ignore_errors=True)
    with tarfile.open(archive) as tar:
        tar.extractall(source.parent, members=(m for m in tar if not m.issym()), filter="data")
    project = source / "meson.build"
    text = project.read_text()
    for folder in ("docs", "tests"):
        text = text.replace(f"subdir('{folder}/')", "")
    project.write_text(text)
    data = source / "data/meson.build"
    text = data.read_text()
    data.write_text(text[:text.index("# Do not rely")] + text[text.index("# install appstream.conf"):])
    obj = graphics.WORK / "objects/appstream"
    shutil.rmtree(obj, ignore_errors=True)
    env = graphics.target_env()
    env.update({"PATH": f"{graphics.WORK}/native/bin:{graphics.ROOT}/build/toolchain/bin:{os.environ['PATH']}", "HOME": str(graphics.WORK / "home"), "PKG_CONFIG_SYSROOT_DIR": str(SYSROOT),
                "PKG_CONFIG_LIBDIR": f"{SYSROOT}/usr/lib/pkgconfig:{SYSROOT}/usr/share/pkgconfig"})
    graphics.run(["meson", "setup", obj, source, f"--cross-file={graphics.write_meson_cross_file()}",
                  f"--native-file={graphics.WORK / 'meson-native.ini'}", "--prefix=/usr", "--libdir=lib",
                  "--sysconfdir=/etc", "--localstatedir=/var", "--wrap-mode=nofallback", "--buildtype=release",
                  "-Ddebug=false", *package["meson_options"]], graphics.ROOT, "appstream", env)
    graphics.run(["ninja", "-C", obj, "-j4"], graphics.ROOT, "appstream", env)
    env["DESTDIR"] = str(SYSROOT)
    graphics.run(["ninja", "-C", obj, "install"], graphics.ROOT, "appstream", env)
    stamp.write_text(recipe + "\n")


def main():
    graphics.DOCS = graphics.ROOT / "docs/flatpak"
    graphics.DOCS.mkdir(parents=True, exist_ok=True)
    everything = json.loads((graphics.ROOT / "config/flatpak-sources.json").read_text())
    graphics.PACKAGES = everything
    graphics.sources()
    e2p()
    # En orden: lo anterior a AppStream, AppStream y lo que depende de ella.
    at = next(i for i, p in enumerate(everything) if p["name"] == "appstream")
    graphics.PACKAGES = everything[:at]
    graphics.packages()
    appstream(everything[at])
    graphics.PACKAGES = everything[at + 1:]
    graphics.packages()


if __name__ == "__main__":
    main()
