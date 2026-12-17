#!/usr/bin/env bash
# Build an RPM package with rpmbuild. Run on Linux after `cargo build --release`.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed -E 's/.*"(.*)"/\1/')"
ARCH="$(uname -m)"
TOP="$ROOT/dist/rpmbuild"
rm -rf "$TOP"
mkdir -p "$TOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}

cp "$ROOT/target/release/openreel" "$TOP/SOURCES/openreel"
cp "$ROOT/packaging/linux/openreel.desktop" "$TOP/SOURCES/openreel.desktop"
cp "$ROOT/packaging/linux/openreel.metainfo.xml" "$TOP/SOURCES/openreel.metainfo.xml"
for SIZE in 16 24 32 48 64 128 256 512; do
  cp "$ROOT/packaging/icons/${SIZE}x${SIZE}.png" "$TOP/SOURCES/openreel-${SIZE}.png"
done

cat > "$TOP/SPECS/openreel.spec" <<EOF
Name:           openreel
Version:        ${VERSION}
Release:        1%{?dist}
Summary:        Editor de vídeo desktop open source (Rust + FFmpeg)
License:        MIT
Url:            https://github.com/St3rbenK/openreel
Source0:        openreel
Source1:        openreel.desktop
Source2:        openreel.metainfo.xml
Source3:        openreel-16.png
Source4:        openreel-24.png
Source5:        openreel-32.png
Source6:        openreel-48.png
Source7:        openreel-64.png
Source8:        openreel-128.png
Source9:        openreel-256.png
Source10:       openreel-512.png
BuildArch:      ${ARCH}
AutoReqProv:    no

%description
OpenReel é um editor de vídeo local, gratuito e open source com timeline
multi-trilha, legendas SRT, efeitos de cor, velocidade, overlay, texto e
exportação MP4/MP3/GIF via FFmpeg.

%install
mkdir -p %{buildroot}/usr/bin
mkdir -p %{buildroot}/usr/share/applications
mkdir -p %{buildroot}/usr/share/metainfo
install -m 755 %{SOURCE0} %{buildroot}/usr/bin/openreel
install -m 644 %{SOURCE1} %{buildroot}/usr/share/applications/openreel.desktop
install -m 644 %{SOURCE2} %{buildroot}/usr/share/metainfo/openreel.metainfo.xml
mkdir -p %{buildroot}/usr/share/icons/hicolor/16x16/apps
install -m 644 %{SOURCE3} %{buildroot}/usr/share/icons/hicolor/16x16/apps/openreel.png
mkdir -p %{buildroot}/usr/share/icons/hicolor/24x24/apps
install -m 644 %{SOURCE4} %{buildroot}/usr/share/icons/hicolor/24x24/apps/openreel.png
mkdir -p %{buildroot}/usr/share/icons/hicolor/32x32/apps
install -m 644 %{SOURCE5} %{buildroot}/usr/share/icons/hicolor/32x32/apps/openreel.png
mkdir -p %{buildroot}/usr/share/icons/hicolor/48x48/apps
install -m 644 %{SOURCE6} %{buildroot}/usr/share/icons/hicolor/48x48/apps/openreel.png
mkdir -p %{buildroot}/usr/share/icons/hicolor/64x64/apps
install -m 644 %{SOURCE7} %{buildroot}/usr/share/icons/hicolor/64x64/apps/openreel.png
mkdir -p %{buildroot}/usr/share/icons/hicolor/128x128/apps
install -m 644 %{SOURCE8} %{buildroot}/usr/share/icons/hicolor/128x128/apps/openreel.png
mkdir -p %{buildroot}/usr/share/icons/hicolor/256x256/apps
install -m 644 %{SOURCE9} %{buildroot}/usr/share/icons/hicolor/256x256/apps/openreel.png
mkdir -p %{buildroot}/usr/share/icons/hicolor/512x512/apps
install -m 644 %{SOURCE10} %{buildroot}/usr/share/icons/hicolor/512x512/apps/openreel.png

%files
/usr/bin/openreel
/usr/share/applications/openreel.desktop
/usr/share/icons/hicolor/*/apps/openreel.png
/usr/share/metainfo/openreel.metainfo.xml

%changelog
* Thu Dec 17 2026 OpenReel contributors - ${VERSION}-1
- Release ${VERSION}
EOF

rpmbuild --define "_topdir $TOP" -bb "$TOP/SPECS/openreel.spec"
mkdir -p "$ROOT/dist"
find "$TOP/RPMS" -name '*.rpm' -exec cp {} "$ROOT/dist/" \;
rm -rf "$TOP"
ls "$ROOT"/dist/*.rpm | tail -1
