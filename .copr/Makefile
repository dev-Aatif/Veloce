SHELL := /bin/bash
outdir ?= .
spec ?= veloce.spec

.PHONY: srpm

srpm:
	@set -euo pipefail; \
	if [ "$$(id -u)" = "0" ]; then \
		missing=""; \
		command -v cargo >/dev/null 2>&1 || missing="$$missing cargo"; \
		command -v rpmbuild >/dev/null 2>&1 || missing="$$missing rpm-build"; \
		command -v tar >/dev/null 2>&1 || missing="$$missing tar"; \
		command -v xz >/dev/null 2>&1 || missing="$$missing xz"; \
		command -v git >/dev/null 2>&1 || missing="$$missing git"; \
		if [ -n "$$missing" ]; then \
			dnf -y --setopt=install_weak_deps=False install $$missing; \
		fi; \
	fi; \
	cargo_ver="$$(awk -F'"' '/^version = / { print $$2; exit }' Cargo.toml)"; \
	spec_ver="$$(awk '/^Version:/ { print $$2; exit }' "$(spec)")"; \
	if [ "$$cargo_ver" != "$$spec_ver" ]; then \
		echo "Error: Cargo.toml version ($$cargo_ver) does not match $(spec) Version ($$spec_ver)" >&2; \
		exit 1; \
	fi; \
	mkdir -p "$(outdir)"; \
	tmpdir="$$(mktemp -d)"; \
	trap 'rm -rf "$$tmpdir"' EXIT; \
	if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then \
		git archive --format=tar.gz --prefix="Veloce-$${cargo_ver}/" HEAD > "$$tmpdir/Veloce-$${cargo_ver}.tar.gz"; \
	else \
		tar --transform="s,^\\.,Veloce-$${cargo_ver}," \
			--exclude='./.git' \
			--exclude='./target' \
			--exclude='./dist' \
			--exclude='./.audit' \
			-czf "$$tmpdir/Veloce-$${cargo_ver}.tar.gz" .; \
	fi; \
	mkdir -p "$$tmpdir/src"; \
	tar -xzf "$$tmpdir/Veloce-$${cargo_ver}.tar.gz" -C "$$tmpdir/src"; \
	cargo vendor --locked --manifest-path "$$tmpdir/src/Veloce-$${cargo_ver}/Cargo.toml" "$$tmpdir/vendor" >/dev/null; \
	XZ_OPT="-T0" tar -C "$$tmpdir" -cJf "$$tmpdir/veloce-$${cargo_ver}-vendor.tar.xz" vendor; \
	rpmbuild -bs \
		--define "_sourcedir $$tmpdir" \
		--define "_srcrpmdir $(outdir)" \
		"$(spec)"
