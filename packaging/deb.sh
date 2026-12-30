#!/bin/sh
set -e
P=$PWD/dist/pkg
install -Dm755 target/release/noir $P/usr/bin/noir
install -Dm644 noir.desktop $P/usr/share/applications/noir.desktop
install -Dm644 packaging/noir.png $P/usr/share/icons/hicolor/256x256/apps/noir.png
install -Dm644 packaging/noir.metainfo.xml $P/usr/share/metainfo/noir.metainfo.xml
mkdir -p $P/DEBIAN debian && touch debian/control
DEPS=$(dpkg-shlibdeps -O target/release/noir | sed 's/^shlibs:Depends=//')
printf 'Package: noir\nVersion: 0.2.0\nArchitecture: amd64\nMaintainer: Rico <noreply@example.com>\nDepends: %s\nSection: web\nPriority: optional\nDescription: Noir, a private black-and-white browser\n No AI, encrypted history, gaming mode.\n' "$DEPS" > $P/DEBIAN/control
dpkg-deb --root-owner-group --build $P dist/noir_0.2.0_amd64.deb
