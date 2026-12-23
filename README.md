<p align="center"><img src="website/assets/mark.svg" width="88" alt="CairnOS"></p>
<h1 align="center">CairnOS</h1>
<p align="center"><strong>Your PC. Your pace.</strong></p>
<p align="center">[English](README.md) · [Español](README.es.md)</p>

An independent Linux distribution, built from verified upstream sources, with its own Wayland compositor and desktop developed in Rust. In active development and used daily on real hardware.

<p align="center"><a href="https://cairnos.cesadev.workers.dev/">Website</a> · <a href="https://github.com/cesardev31/cairnOS/releases/tag/usb-live">Download live ISO</a> · <a href="docs/ARCHITECTURE.md">Explore the architecture</a></p>

![Desktop](docs/design/screenshots/en/desktop.png)

## A desktop with its own character

The dock, dynamic island, notifications, settings and app store belong to the same desktop. CairnOS targets your actual PC: UEFI boot, physical storage and hardware acceleration.

![Terminal with three tabs](docs/design/screenshots/en/terminal.png)

<table><tr><td><img src="docs/design/screenshots/en/notes.png" alt="Notes with folders and checklists" width="520"></td><td><img src="docs/design/screenshots/en/monitor.png" alt="System Monitor" width="520"></td></tr></table>

*English UI renders generated from CairnOS components with example data. These illustrate the interface, not a hardware benchmark.*

## The experience starts before the desktop

A custom UEFI menu, written in **Tarn**, brings CairnOS and other installed operating systems into the same visual experience. It scans EFI directories across the machine's disks at boot, without maintaining a manual list or writing to other systems' disks.

![CairnOS multiboot menu showing CairnOS and CachyOS](docs/design/screenshots/en/boot-menu.png)

*English menu rendered by the UEFI firmware test harness; not a physical boot capture.*

Select a system with the keyboard; CairnOS starts automatically after five seconds unless a key is pressed. CairnOS uses its GRUB recovery path, while other systems start through their own loaders. A small C bridge handles the UEFI calling convention.

[Boot menu design, recovery and validation →](docs/boot/menu.md)

## Under the surface

| | |
| :--- | :--- |
| **System components** | Rust components in a shared Cargo workspace: init, compositor, shell and system services. |
| **Build tools & boot menu** | Own build and publication tools, and the UEFI menu, use Tarn under `tools/`. C bridges the firmware ABI where needed. |
| **Upstream foundations** | Linux, Mesa, glibc and other upstream projects retain their original languages. CairnOS does not claim to rewrite the whole stack in Rust. |
| **System updates** | pacman and the signed `[cairn]` repository deliver the base system. Boot recovery and application rollback have separate scopes. |
| **Your applications** | Windowed apps from Flathub; terminal tools from signed Nixpkgs binaries. Managed per user with `cairn`, outside the base. |

## Try it from a USB

The download is a development prerelease for x86_64 UEFI PCs, without Secure Boot. The published ISO has integrity and filesystem checks; **that particular build has not been boot-tested**. Daily use of an installed system does not validate a newly generated ISO. Read the release notes before installing.

[**Download live ISO ↗**](https://github.com/cesardev31/cairnOS/releases/download/usb-live/cairnos.iso) · [Checksum](https://github.com/cesardev31/cairnOS/releases/download/usb-live/cairnos.iso.sha256) · [USB and installation guide](docs/usb/README.md)

Writing an image to a USB erases its contents. Back up your data and verify the target device.

## One command, your tools

```sh
# Install a terminal tool
cairn install git

# Install a graphical app
cairn install org.mozilla.firefox

# Find an application
cairn search editor

# Update your programs
cairn update

# Update CairnOS
cairn system

# Undo the last terminal-program change
cairn rollback

# Remove unused data and old versions; discards rollback history
cairn clean
```

[Build and test commands](docs/programs/README.md)

## Build & contribute

Start with [PLAN.md](PLAN.md) and [the architecture](docs/ARCHITECTURE.md). Components of the running system live in `crates/`; own tooling lives in `tools/`.

On an installed CairnOS development machine:

```sh
make host-tools
make test-host-tools
build/host/bin/publish --check
```

This prepares the upstream toolchain and checks the desktop publication pipeline without uploading a release. Building the kernel, graphics dependencies or a full image also requires the documented builder prerequisites.

[Toolchain guide](docs/toolchain/README.md) · [Project rules](AGENTS.md)

## Evidence over promises

Subsystems keep commands, logs and JSON results under `docs/`. Hardware support and feature validation are specific to the recorded setup; do not interpret a screenshot or a passing unit test as universal hardware support.

[Graphics & hardware](docs/graphics/README.md) · [Applications](docs/apps/README.md) · [Energy](docs/energy/README.md) · [ISO validation](docs/usb/publication/README.md)

Found a problem? Include hardware, the running version and reproduction steps in an [issue](https://github.com/cesardev31/cairnOS/issues).

## License notices

Upstream licenses are recorded alongside their source manifests and under subsystem license directories in `docs/`. Consult those notices for the relevant component.
