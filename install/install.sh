#!/bin/sh
# Installs the `rustvel` command.
#
#   curl -fsSL https://raw.githubusercontent.com/hostfog/rustvel/main/install/install.sh | sh
#
# It needs Rust (https://rustup.rs). Set RUSTVEL_PATH to a checkout to install from it, or RUSTVEL_REPO to use
# another git address. Nothing outside ~/.cargo is touched.

set -eu

repo="${RUSTVEL_REPO:-https://github.com/hostfog/rustvel}"

say() { printf '  %s\n' "$1"; }
fail() { printf '  %s\n' "$1" >&2; exit 1; }

if ! command -v cargo >/dev/null 2>&1; then
  say "Rustvel needs Rust, and cargo wasn't found."
  say "Install it from https://rustup.rs, open a new terminal, and run this again."
  exit 1
fi

# Rust 1.82 or newer.
version="$(rustc --version | sed -n 's/^rustc \([0-9]*\)\.\([0-9]*\).*/\1 \2/p')"
major="${version% *}"
minor="${version#* }"
if [ "${major:-0}" -lt 1 ] || { [ "${major:-0}" -eq 1 ] && [ "${minor:-0}" -lt 82 ]; }; then
  fail "Rustvel needs Rust 1.82 or newer (you have $(rustc --version | cut -d' ' -f2)). Run: rustup update"
fi

say "Installing the rustvel command (this takes a few minutes the first time)..."
if [ -n "${RUSTVEL_PATH:-}" ]; then
  cargo install --path "$RUSTVEL_PATH/crates/rustvel-cli" --locked --force
else
  # crates.io first; the GitHub source when crates.io can't be reached.
  cargo install rustvel-cli --locked --force || cargo install --git "$repo" rustvel-cli --locked --force
fi

say ""
say "Done. $(rustvel --version 2>/dev/null || echo 'rustvel is installed')."
case ":$PATH:" in
  *":$HOME/.cargo/bin:"*) ;;
  *) say "Add ~/.cargo/bin to your PATH to use it: export PATH=\"\$HOME/.cargo/bin:\$PATH\"" ;;
esac
say ""
say "Make an app:"
say "  rustvel new"
