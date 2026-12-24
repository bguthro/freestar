# Freestar: thin wrappers over the real scripts. Nothing here is new logic.
# The scripts and the Docker volumes track their own inputs (see os/README.md,
# "Build time"), so every target is phony.
#
#   make root                  build the root image         -> out/os/root-<ver>.sqfs
#   make package               sign a release from that     -> out/pkg/*.iscope.sign
#   make verify                check the newest package
#   make install UNIT=host     upload the newest package to a unit
#   make release UNIT=host     root + package + verify + install
#   make test                  Python wiring tests
#   make check                 cargo test and clippy for every daemon, then those (what CI runs)
#   make cold                  forget the build caches (next build is cold)
#
# UNIT is the unit's host name or address; it is not stored in the repo.

KEY    ?= $(HOME)/.config/freestar/release-key.pem
KERNEL ?= out/p3i/zImage
PKG    := out/pkg
NEWEST  = $$(ls -t $(PKG)/*.iscope.sign | head -1)

.PHONY: root package verify install release test check cold clean-tree

# A release comes from a clean tree (CLAUDE.md).
clean-tree:
	@test -z "$$(git status --porcelain)" || { echo "tree is not clean: commit first"; exit 1; }

root:
	os/build.sh out/p2 out/os

package: clean-tree
	@test -f $(KERNEL) || { echo "missing $(KERNEL) (release kernel is p3i)"; exit 1; }
	@ROOT=$$(ls -t out/os/root-*.sqfs | head -1); echo "root: $$ROOT"; \
	rm -rf $(PKG); \
	cd tools && uv run python ../os/update/freestar-release build \
	  --zimage ../$(KERNEL) --root ../$$ROOT --out ../$(PKG) --key $(KEY)

verify:
	uv run --project tools python os/update/freestar-release verify $(NEWEST)

install:
	@test -n "$(UNIT)" || { echo "usage: make install UNIT=<host>"; exit 1; }
	os/update/freestar-upload $(UNIT) $(NEWEST)

release: root package verify install

test:
	cd tools && uv run --extra dev pytest -q

check:
	@for m in daemons/*/Cargo.toml; do c=$$(dirname $$m); echo "== $$c"; \
	(cd $$c && cargo test --locked -q -- --test-threads=1 && cargo clippy --locked --all-targets -- -D warnings) || exit 1; done
	$(MAKE) test

cold:
	docker volume rm freestar-rust-target freestar-base-root
