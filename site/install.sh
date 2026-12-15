#!/bin/sh
set -eu

REPO="danielnadar75/vix"

OS=$(uname -s)
ARCH=$(uname -m)

case "$OS" in
  Darwin) TARGET_OS="apple-darwin" ;;
  Linux)  TARGET_OS="unknown-linux-gnu" ;;
  *)      echo "Error: Unsupported OS '$OS'"; exit 1 ;;
esac

case "$ARCH" in
  arm64|aarch64) TARGET_ARCH="aarch64" ;;
  x86_64|amd64)  TARGET_ARCH="x86_64" ;;
  *)             echo "Error: Unsupported architecture '$ARCH'"; exit 1 ;;
esac

TARGET="${TARGET_ARCH}-${TARGET_OS}"
echo "Detected target: $TARGET"

if [ -n "${VIX_VERSION:-}" ]; then
  TAG="$VIX_VERSION"
else
  echo "Resolving latest version..."
  LATEST_URL=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest" || true)
  TAG=$(printf '%s' "$LATEST_URL" | sed -n 's|.*/releases/tag/\([^/?#]*\).*|\1|p')
  if [ -z "$TAG" ]; then
    echo "Error: Failed to resolve latest version (no published GitHub release found, or set VIX_VERSION=v0.3.0)"
    exit 1
  fi
fi

echo "Installing vix version $TAG"

TMPDIR=$(mktemp -d)
trap 'rm -rf "$TMPDIR"' EXIT

echo "Downloading release archive..."
TARBALL="vix-${TAG}-${TARGET}.tar.gz"
DOWNLOAD_URL="https://github.com/${REPO}/releases/download/${TAG}/${TARBALL}"
CHECKSUM_URL="https://github.com/${REPO}/releases/download/${TAG}/SHA256SUMS.txt"

curl -fsSL -o "$TMPDIR/$TARBALL" "$DOWNLOAD_URL"
curl -fsSL -o "$TMPDIR/SHA256SUMS.txt" "$CHECKSUM_URL"

echo "Verifying checksum..."
cd "$TMPDIR"
EXPECTED=$(grep -F "$TARBALL" SHA256SUMS.txt || true)
if [ -z "$EXPECTED" ]; then
  echo "Error: Checksum entry for '$TARBALL' not found in SHA256SUMS.txt"
  exit 1
fi
if command -v sha256sum >/dev/null 2>&1; then
  printf '%s\n' "$EXPECTED" | sha256sum -c -
elif command -v shasum >/dev/null 2>&1; then
  printf '%s\n' "$EXPECTED" | shasum -a 256 -c -
else
  echo "Warning: sha256sum or shasum not found, skipping checksum verification"
fi

tar -xzf "$TARBALL"

INSTALL_DIR="${VIX_INSTALL_DIR:-$HOME/.local/bin}"
MAN_DIR="$HOME/.local/share/man/man1"

mkdir -p "$INSTALL_DIR"
mkdir -p "$MAN_DIR"

mv vix "$INSTALL_DIR/"
chmod +x "$INSTALL_DIR/vix"
if [ -f man/vix.1 ]; then
  mv man/vix.1 "$MAN_DIR/"
fi

echo "vix $TAG installed successfully to $INSTALL_DIR/vix"

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) echo "Hint: Add '$INSTALL_DIR' to your PATH" ;;
esac
