.PHONY: sources bootstrap verify-bootstrap boot-tools kernel initramfs efi boot-images test-boot run run-uefi run-rescue run-rescue-uefi base-sources base-packages graphics-sources graphics-packages desktop-sources root-image root-config base-system test-base account-password
sources:
	python3 scripts/bootstrap.py fetch

bootstrap:
	python3 scripts/bootstrap.py build

verify-bootstrap:
	python3 scripts/verify_bootstrap.py

boot-tools:
	python3 scripts/build_boot.py tools

kernel: boot-tools
	python3 scripts/build_boot.py kernel

initramfs:
	python3 scripts/build_boot.py initramfs

efi:
	python3 scripts/build_boot.py efi

boot-images:
	python3 scripts/build_boot.py build

test-boot:
	python3 scripts/qemu_boot.py test

run:
	python3 scripts/qemu_base.py run

run-uefi:
	python3 scripts/qemu_base.py run --uefi

run-rescue:
	python3 scripts/qemu_boot.py run

run-rescue-uefi:
	python3 scripts/qemu_boot.py run --uefi

base-sources:
	python3 scripts/build_base.py sources

base-packages: base-sources
	python3 scripts/build_base.py packages

graphics-sources:
	python3 scripts/build_graphics.py sources

graphics-packages: graphics-sources
	python3 scripts/build_graphics.py packages

desktop-sources:
	python3 scripts/build_desktop.py sources

root-image:
	python3 scripts/root_image.py

root-config:
	python3 scripts/root_image.py --sync-config

base-system: kernel base-packages initramfs
	python3 scripts/root_image.py
	python3 scripts/build_boot.py efi --profile base

test-base:
	python3 scripts/qemu_base.py test

account-password:
	python3 scripts/accounts.py
