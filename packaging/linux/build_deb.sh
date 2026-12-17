#!/usr/bin/env bash
# Build a Debian/Ubuntu .deb package. Run on Linux after `cargo build --release`.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed -E 's/.*"(.*)"/\1/')"
ARCH="${ARCH:-$(dpkg --print-architecture)}"
STAGE="$ROOT/dist/deb/openreel_${VERSION}_${ARCH}"
rm -rf "$STAGE"
mkdir -p \
  "$STAGE/DEBIAN" \
  "$STAGE/usr/bin" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/metainfo"

install -m 755 "$ROOT/target/release/openreel" "$STAGE/usr/bin/openreel"
install -m 644 "$ROOT/packaging/linux/openreel.desktop" "$STAGE/usr/share/applications/openreel.desktop"
install -m 644 "$ROOT/packaging/linux/openreel.metainfo.xml" "$STAGE/usr/share/metainfo/openreel.metainfo.xml"
for SIZE in 16 24 32 48 64 128 256 512; do
  DIR="$STAGE/usr/share/icons/hicolor/${SIZE}x${SIZE}/apps"
  mkdir -p "$DIR"
  install -m 644 "$ROOT/packaging/icons/${SIZE}x${SIZE}.png" "$DIR/openreel.png"
done

cat > "$STAGE/DEBIAN/control" <<EOF
Package: openreel
Version: ${VERSION}
Section: video
Priority: optional
Architecture: ${ARCH}
Depends: libc6, libgcc-s1, libxcb1, libxkbcommon0, libgl1, libegl1, libx11-6, libxcursor1, libxi6, libxrandr2, libwayland-client0, libwayland-egl1, libasound2t64 | libasound2, libpipewire-0.3-0, libfontconfig1, libfreetype6, xdg-desktop-portal, ffmpeg
Recommends: ffplay
Maintainer: OpenReel contributors <openreel@users.noreply.github.com>
Description: Editor de vídeo desktop open source (Rust + FFmpeg)
 OpenReel é um editor de vídeo local, gratuito e open source com timeline
 multi-trilha, legendas SRT, efeitos de cor, velocidade, overlay, texto e
 exportação MP4/MP3/GIF via FFmpeg.
Homepage: https://github.com/St3rbenK/openreel
EOF

mkdir -p "$ROOT/dist"
dpkg-deb --build --root-owner-group "$STAGE" "$ROOT/dist/openreel_${VERSION}_${ARCH}.deb"
rm -rf "$ROOT/dist/deb"
echo "$ROOT/dist/openreel_${VERSION}_${ARCH}.deb"
