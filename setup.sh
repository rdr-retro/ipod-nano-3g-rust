#!/usr/bin/env bash
# setup.sh - Install dependencies for iPod Nano 3G bare-metal Rust firmware
#
# This script installs:
#   - Go (for building wInd3x)
#   - ARM cross-compilation toolchain (binutils-arm-none-eabi)
#   - libusb-1.0 development headers (for wInd3x USB communication)
#
# Runs without sudo by downloading tarballs to local directories.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
BASE="$HOME"
WIN3X_DIR="$ROOT/research/wInd3x"
GO_TARBALL="/tmp/kilo/go1.24.1.linux-amd64.tar.gz"
LIBUSB_TARBALL="/tmp/kilo/libusb-1.0.27.tar.bz2"

mkdir -p /tmp/kilo "$BASE"

echo "==> Checking Go installation"
if ! command -v go >/dev/null 2>&1; then
    if [ ! -f "$GO_TARBALL" ]; then
        echo "    Downloading Go 1.24.1..."
        curl -sL -o "$GO_TARBALL" https://go.dev/dl/go1.24.1.linux-amd64.tar.gz
    fi
    echo "    Extracting Go to $BASE/go"
    tar -xzf "$GO_TARBALL" -C "$BASE"
    export PATH="$BASE/go/bin:$PATH"
else
    echo "    Go already installed: $(go version)"
    export PATH="$BASE/go/bin:$PATH"
fi

echo "==> Checking ARM cross toolchain"
if [ ! -x "$BASE/arm-tools/usr/bin/arm-none-eabi-ld" ]; then
    echo "    Downloading binutils-arm-none-eabi and gcc-arm-none-eabi packages..."
    cd /tmp/kilo
    apt download binutils-arm-none-eabi gcc-arm-none-eabi 2>/dev/null || true
    for deb in /tmp/kilo/binutils-arm-none-eabi_*.deb /tmp/kilo/gcc-arm-none-eabi_*.deb; do
        [ -f "$deb" ] && dpkg-deb -x "$deb" "$BASE/arm-tools" 2>/dev/null || true
    done
    echo "    ARM toolchain extracted to $BASE/arm-tools"
else
    echo "    ARM toolchain already installed"
fi

echo "==> Checking libusb-1.0"
if [ ! -f "$BASE/libusb/lib/pkgconfig/libusb-1.0.pc" ]; then
    if [ ! -f "$LIBUSB_TARBALL" ]; then
        echo "    Downloading libusb-1.0.27..."
        curl -sL -o "$LIBUSB_TARBALL" https://github.com/libusb/libusb/releases/download/v1.0.27/libusb-1.0.27.tar.bz2
    fi
    echo "    Building libusb-1.0.27..."
    cd /tmp/kilo
    tar -xjf "$LIBUSB_TARBALL"
    cd libusb-1.0.27
    ./configure --prefix="$BASE/libusb" --disable-shared --enable-static --disable-udev >/dev/null 2>&1
    make -j"$(nproc)" >/dev/null 2>&1
    make install >/dev/null 2>&1
    echo "    libusb installed to $BASE/libusb"
else
    echo "    libusb already installed"
fi

echo "==> Adding Rust sources (core is built for armv5te-none-eabi, a tier 3 target)"
rustup component add rust-src

echo "==> Building wInd3x tool"
export PATH="$BASE/go/bin:$PATH"
export PKG_CONFIG_PATH="$BASE/libusb/lib/pkgconfig:${PKG_CONFIG_PATH:-}"
if [ ! -d "$WIN3X_DIR" ]; then
    git clone https://github.com/freemyipod/wInd3x.git "$WIN3X_DIR"
    git -C "$WIN3X_DIR" checkout 3c0f2a6f36424cfa9d6ba5826e9461c45bd551f9
fi
cd "$WIN3X_DIR"
go build ./cmd/wInd3x 2>&1 | tail -3
echo "    wInd3x built at $WIN3X_DIR/wInd3x"

echo "==> Setup complete"
echo "    Add to your PATH: export PATH=$BASE/go/bin:\$PATH"
echo "    ARM tools at: $BASE/arm-tools/usr/bin"
