.PHONY: sources bootstrap verify-bootstrap boot-tools kernel initramfs efi phase2 test-boot run run-uefi
sources:
	python3 scripts/bootstrap.py fetch

bootstrap:
	python3 scripts/bootstrap.py build

verify-bootstrap:
	python3 scripts/verify-bootstrap.py

boot-tools:
	python3 scripts/phase2.py tools

kernel:
	python3 scripts/phase2.py kernel

initramfs:
	python3 scripts/phase2.py initramfs

efi:
	python3 scripts/phase2.py efi

phase2:
	python3 scripts/phase2.py build

test-boot:
	python3 scripts/qemu-phase2.py test

run:
	python3 scripts/qemu-phase2.py run

run-uefi:
	python3 scripts/qemu-phase2.py run --uefi
