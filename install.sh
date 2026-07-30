#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Cortex capture currently requires macOS." >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${CORTEX_INSTALL_PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
LIBEXEC_DIR="$PREFIX/libexec"
SIGNING_IDENTITY="${CORTEX_CODESIGN_IDENTITY:--}"

for command in cargo swiftc codesign; do
  if ! command -v "$command" >/dev/null 2>&1; then
    echo "Missing required build tool: $command" >&2
    echo "Install Xcode Command Line Tools and Rust, then retry." >&2
    exit 1
  fi
done

mkdir -p "$BIN_DIR" "$LIBEXEC_DIR" "$SCRIPT_DIR/target/native"

echo "Building the Cortex local capture agent…"
cargo build --manifest-path "$SCRIPT_DIR/Cargo.toml" --release

echo "Building the privacy-preserving ScreenCaptureKit observer…"
swiftc -parse-as-library "$SCRIPT_DIR/native/CortexObserve.swift" \
  -O \
  -o "$SCRIPT_DIR/target/native/cortex-observe" \
  -framework AppKit \
  -framework CoreGraphics \
  -framework ScreenCaptureKit \
  -framework Vision

install -m 0755 "$SCRIPT_DIR/target/release/cortex" "$BIN_DIR/cortex"
install -m 0755 "$SCRIPT_DIR/target/native/cortex-observe" "$LIBEXEC_DIR/cortex-observe"

codesign --force --sign "$SIGNING_IDENTITY" "$BIN_DIR/cortex" >/dev/null
codesign --force --sign "$SIGNING_IDENTITY" "$LIBEXEC_DIR/cortex-observe" >/dev/null

echo
echo "Installed Cortex capture:"
echo "  $BIN_DIR/cortex"
echo "  $LIBEXEC_DIR/cortex-observe"
if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
  echo
  echo "Add Cortex to your shell:"
  echo "  echo 'export PATH=\"$BIN_DIR:\$PATH\"' >> ~/.zshrc"
  echo "  source ~/.zshrc"
fi
echo
echo "Next:"
echo "  cortex login"
echo "  cortex doctor"
echo "  cortex install"
