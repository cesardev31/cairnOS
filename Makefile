.PHONY: builder sources bootstrap verify-bootstrap boot-tools kernel initramfs boot-tool loader efi boot-images test-boot run run-uefi run-rescue run-rescue-uefi base-sources base-packages graphics-sources graphics-packages desktop-sources root-image root-config base-system test-base account-password

builder:
	./scripts/in_builder.sh /bin/sh

ifeq ($(IN_BUILDER),1)
sources:
	python3 scripts/bootstrap.py fetch
bootstrap:
	python3 scripts/bootstrap.py build
verify-bootstrap:
	python3 scripts/verify_bootstrap.py
base-sources:
	python3 scripts/build_base.py sources
base-packages: base-sources
	python3 scripts/build_base.py packages
root-image: package-repo
	python3 scripts/root_image.py
base-system: kernel base-packages initramfs package-repo
	python3 scripts/root_image.py
	python3 scripts/build_boot.py efi --profile base
else
sources bootstrap base-sources base-packages root-image base-system:
	./scripts/in_builder.sh make IN_BUILDER=1 $@
verify-bootstrap:
	./scripts/in_builder.sh --root make IN_BUILDER=1 verify-bootstrap
endif

boot-tools:
	python3 scripts/build_boot.py tools

kernel: boot-tools
	python3 scripts/build_boot.py kernel

initramfs:
	python3 scripts/build_boot.py initramfs

boot-tool:
	python3 scripts/build_boot.py tool

loader:
	python3 scripts/build_boot.py loader

efi:
	python3 scripts/build_boot.py efi

ifeq ($(IN_BUILDER),1)
boot-images:
	python3 scripts/build_boot.py build
else
boot-images:
	./scripts/in_builder.sh make IN_BUILDER=1 boot-images
endif

test-boot:
	python3 scripts/testbed.py boot test

run:
	python3 scripts/testbed.py base run

run-uefi:
	python3 scripts/testbed.py base run --uefi

run-rescue:
	python3 scripts/testbed.py boot run

run-rescue-uefi:
	python3 scripts/testbed.py boot run --uefi

graphics-sources:
	python3 scripts/build_graphics.py sources


desktop-sources:
	python3 scripts/build_desktop.py sources

.PHONY: desktop-packages
desktop-packages:
	python3 scripts/build_desktop.py packages


.PHONY: flatpak test-flathub test-steam
ifeq ($(IN_BUILDER),1)
# Flatpak y OSTree, con los que `cairn` instala las apps de Flathub.
flatpak: desktop-packages
	python3 scripts/build_flatpak.py
else
flatpak:
	./scripts/in_builder.sh make IN_BUILDER=1 $@
endif

test-flathub:
	python3 scripts/testbed_flathub.py

# Steam de Flathub, también desde su .deb oficial; necesita internet.
test-steam:
	python3 scripts/testbed_steam.py

root-config:
	python3 scripts/root_image.py --sync-config

test-base:
	python3 scripts/testbed.py base test

account-password:
	python3 scripts/accounts.py

.PHONY: test-graphics
test-graphics:
	python3 scripts/test_graphics.py

.PHONY: compiler-runtime graphics-compositor graphics-system test-graphics-image
ifeq ($(IN_BUILDER),1)
compiler-runtime: sources bootstrap
	python3 scripts/build_graphics.py compiler-runtime

graphics-packages: graphics-sources compiler-runtime
	python3 scripts/build_graphics.py packages

graphics-compositor: graphics-packages
	python3 scripts/build_compositor.py

graphics-system: graphics-compositor desktop-packages flatpak base-packages kernel initramfs package-repo
	python3 scripts/root_image.py --output images/cairn-graphics.ext4
else
compiler-runtime graphics-packages graphics-compositor graphics-system:
	./scripts/in_builder.sh make IN_BUILDER=1 $@
endif

test-graphics-image:
	python3 scripts/testbed_graphics.py

.PHONY: package-manager-sources package-manager package-tools package-repo test-programs test-packages test-updates
ifeq ($(IN_BUILDER),1)
package-manager-sources:
	python3 scripts/build_package_manager.py sources

package-manager: package-manager-sources compiler-runtime
	python3 scripts/build_package_manager.py packages

package-tools: package-manager-sources
	python3 scripts/build_package_manager.py tools

package-repo: fonts package-manager package-tools ssh-packages kernel initramfs boot-tool loader
	python3 scripts/package_repo.py build
else
package-manager-sources package-manager package-tools package-repo:
	./scripts/in_builder.sh make IN_BUILDER=1 $@
endif

test-programs:
	python3 scripts/testbed_programs.py

test-packages:
	python3 scripts/testbed_packages.py

test-updates:
	python3 scripts/testbed_updates.py

.PHONY: installer-tools installer-media test-installation run-installed
ifeq ($(IN_BUILDER),1)
installer-tools:
	python3 scripts/build_installer_tools.py

installer-media: graphics-compositor kernel initramfs installer-tools package-repo
	python3 scripts/build_install_media.py
else
installer-tools installer-media:
	./scripts/in_builder.sh make IN_BUILDER=1 $@
endif

test-installation:
	python3 scripts/testbed_install.py

run-installed:
	python3 scripts/run_installed.py

.PHONY: test-portals
test-portals:
	python3 scripts/testbed_session.py --portals

# Sonido y pantalla compartida.
.PHONY: test-media
test-media:
	python3 scripts/testbed_session.py --media

# CPU de la isla y los escritorios, y transparencia de la terminal.
.PHONY: test-fluidity
test-fluidity:
	python3 scripts/testbed_session.py --fluidity

# Lo mismo desde el navegador, más elegir un archivo.
.PHONY: test-browser-portals
test-browser-portals:
	python3 scripts/testbed_session.py --browser

.PHONY: test-user-apps
test-user-apps:
	python3 scripts/testbed_user_apps.py

.PHONY: test-controls
test-controls:
	python3 scripts/testbed_controls.py

# Pantalla que se apaga sola, botón de encendido y Ajustes → Energía.
.PHONY: test-energy
test-energy:
	python3 scripts/testbed_energy.py

.PHONY: ssh-sources ssh-packages
ifeq ($(IN_BUILDER),1)
ssh-sources:
	python3 scripts/build_ssh.py sources
ssh-packages: ssh-sources package-manager
	python3 scripts/build_ssh.py packages
else
ssh-sources ssh-packages:
	./scripts/in_builder.sh make IN_BUILDER=1 $@
endif

.PHONY: fonts
fonts:
	python3 scripts/build_fonts.py

# En un equipo con CairnOS: herramientas propias y publicación del escritorio.
.PHONY: host-tools test-host-tools
host-tools:
	python3 scripts/build_host_tools.py

test-host-tools:
	python3 scripts/test_host_tools.py

.PHONY: boot-menu test-boot-menu
boot-menu:
	python3 scripts/build_boot_menu.py

test-boot-menu: boot-menu
	python3 scripts/test_boot_config.py
	python3 scripts/test_boot_menu.py
