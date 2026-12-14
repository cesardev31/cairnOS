.PHONY: sources bootstrap verify-bootstrap
sources:
	python3 scripts/bootstrap.py fetch

bootstrap:
	python3 scripts/bootstrap.py build

verify-bootstrap:
	python3 scripts/verify-bootstrap.py
