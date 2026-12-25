PREFIX ?= $(HOME)/.local
DESTDIR ?=

.PHONY: build check install uninstall
build:
	cargo build --release --locked
check:
	cargo fmt --check
	cargo test --locked
	cargo clippy --locked --all-targets -- -D warnings
	python3 tests/test_backend.py
target/release/cosmic-photolab: Cargo.toml Cargo.lock $(wildcard src/*.rs src/printing/*.rs resources/*.svg)
	cargo build --release --locked
install: target/release/cosmic-photolab
	install -Dm755 target/release/cosmic-photolab $(DESTDIR)$(PREFIX)/bin/cosmic-photolab
	install -Dm644 resources/io.github.alesvomacka.CosmicPhotoLab.desktop $(DESTDIR)$(PREFIX)/share/applications/io.github.alesvomacka.CosmicPhotoLab.desktop
	install -Dm644 resources/io.github.alesvomacka.CosmicPhotoLab.Applet.desktop $(DESTDIR)$(PREFIX)/share/applications/io.github.alesvomacka.CosmicPhotoLab.Applet.desktop
# Flatpak rewrites the command on export. Native launchers need no session PATH setup.
ifneq ($(PREFIX),/app)
	sed -i 's|^Exec=cosmic-photolab |Exec="$(PREFIX)/bin/cosmic-photolab" |' \
		$(DESTDIR)$(PREFIX)/share/applications/io.github.alesvomacka.CosmicPhotoLab.desktop \
		$(DESTDIR)$(PREFIX)/share/applications/io.github.alesvomacka.CosmicPhotoLab.Applet.desktop
endif
	install -Dm644 resources/io.github.alesvomacka.CosmicPhotoLab.metainfo.xml $(DESTDIR)$(PREFIX)/share/metainfo/io.github.alesvomacka.CosmicPhotoLab.metainfo.xml
	install -Dm644 resources/io.github.alesvomacka.CosmicPhotoLab.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/io.github.alesvomacka.CosmicPhotoLab.svg
	install -Dm644 resources/io.github.alesvomacka.CosmicPhotoLab-symbolic.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/symbolic/apps/io.github.alesvomacka.CosmicPhotoLab-symbolic.svg
	install -Dm644 LICENSE $(DESTDIR)$(PREFIX)/share/licenses/cosmic-photolab/LICENSE
	install -Dm644 NOTICE $(DESTDIR)$(PREFIX)/share/licenses/cosmic-photolab/NOTICE
uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/cosmic-photolab $(DESTDIR)$(PREFIX)/share/applications/io.github.alesvomacka.CosmicPhotoLab.desktop $(DESTDIR)$(PREFIX)/share/applications/io.github.alesvomacka.CosmicPhotoLab.Applet.desktop
	rm -f $(DESTDIR)$(PREFIX)/share/metainfo/io.github.alesvomacka.CosmicPhotoLab.metainfo.xml $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/io.github.alesvomacka.CosmicPhotoLab.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/symbolic/apps/io.github.alesvomacka.CosmicPhotoLab-symbolic.svg
	rm -f $(DESTDIR)$(PREFIX)/share/licenses/cosmic-photolab/LICENSE $(DESTDIR)$(PREFIX)/share/licenses/cosmic-photolab/NOTICE

.PHONY: flatpak-source flatpak flatpak-bundle
FLATPAK_BUILDER ?= flatpak-builder
flatpak-source:
	python3 scripts/prepare-flatpak.py
flatpak: flatpak-source
	$(FLATPAK_BUILDER) --user --force-clean --repo=dist/flatpak-repo --install-deps-from=flathub target/flatpak packaging/io.github.alesvomacka.CosmicPhotoLab.json
flatpak-bundle: flatpak
	flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo dist/flatpak-repo dist/cosmic-photolab-$(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)-$(shell flatpak --default-arch).flatpak io.github.alesvomacka.CosmicPhotoLab stable
	python3 scripts/prepare-release-assets.py
