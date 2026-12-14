#!/usr/bin/env python3
"""Inventario de solo lectura; ejecutar desde la terminal local para ver KVM/DRM."""
import datetime
import json
import os
from pathlib import Path
import shutil
import subprocess


def run(*args):
    try:
        result = subprocess.run(args, capture_output=True, text=True, timeout=15)
        return {"exit_code": result.returncode, "stdout": result.stdout.strip(),
                "stderr": result.stderr.strip()}
    except (OSError, subprocess.TimeoutExpired) as error:
        return {"error": str(error)}


root = Path(__file__).resolve().parent.parent
tools = "rustc cargo rustup qemu-system-x86_64 qemu-img node npm python3 cc gcc clang make cmake ninja pkg-config ld bison flex cpio zsh sh gpg xz patch bc meson firefox".split()
report = {
    "captured_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
    "workspace": str(root),
    "tools": {tool: shutil.which(tool) for tool in tools},
    "versions": {tool: run(tool, "--version") for tool in
                 ("rustc", "cargo", "qemu-system-x86_64", "node", "python3")},
    "cpu": run("lscpu", "-J"),
    "memory": run("free", "-b"),
    "pci": run("lspci", "-nnk"),
    "disk": dict(zip(("total", "used", "free"), shutil.disk_usage(root))),
    "uefi_visible": Path("/sys/firmware/efi").exists(),
    "drm_sysfs": sorted(p.name for p in Path("/sys/class/drm").glob("*")),
    "drm_device_nodes": sorted(str(p) for p in Path("/dev/dri").glob("*")),
    "iommu_groups_visible": sorted(p.name for p in Path("/sys/kernel/iommu_groups").glob("*")),
    "kvm": {"device_visible": Path("/dev/kvm").exists()},
    "qemu_accelerators": run("qemu-system-x86_64", "-accel", "help"),
    "qemu_displays": run("qemu-system-x86_64", "-display", "help"),
    "graphics_libraries": run("pkg-config", "--modversion", "wayland-client", "wayland-server", "egl", "gbm", "libinput", "libudev", "xkbcommon"),
    "rust_toolchains": run("rustup", "show"),
}
# KVM_GET_API_VERSION: comprueba acceso al dispositivo sin crear una VM.
try:
    import fcntl
    fd = os.open("/dev/kvm", os.O_RDWR | os.O_CLOEXEC)
    try:
        report["kvm"]["api_version"] = fcntl.ioctl(fd, 0xAE00, 0)
    finally:
        os.close(fd)
except OSError as error:
    report["kvm"]["access_error"] = str(error)
print(json.dumps(report, indent=2, ensure_ascii=False))
