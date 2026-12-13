#!/bin/sh
# Builds dist/rustvel-<version>.zip (and its .sha256): the framework's crates, Cargo.toml, Cargo.lock, README,
# LICENSE and CHANGELOG from the last commit, without the examples, docs, website, tests or CI files.
#
#   sh tools/release-zip.sh

set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
name="rustvel-$version"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

git archive --format=tar --prefix="$name/" HEAD | tar -x -C "$work"
cd "$work/$name"
rm -rf examples docs website tools install packages .github CODE_OF_CONDUCT.md CONTRIBUTING.md SECURITY.md PUBLISHING.md \
  rustfmt.toml .gitignore crates/*/tests
# Only the crates are left in the workspace; the examples were the only users of the `rustvel` entry.
sed -i.bak 's|members = \["crates/\*", "examples/\*"\]|members = ["crates/*"]|; /^rustvel = { path = "crates\/rustvel"/d' Cargo.toml
rm Cargo.toml.bak
grep -q '^members = \["crates/\*"\]' Cargo.toml || { echo "Couldn't update the workspace members" >&2; exit 1; }

mkdir -p "$root/dist"
rm -f "$root/dist/$name.zip"
cd "$work"
python3 - "$name" "$root/dist/$name.zip" <<'EOF'
import os, sys, zipfile
folder, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for d, _, files in sorted(os.walk(folder)):
        for f in sorted(files):
            z.write(os.path.join(d, f))
EOF
cd "$root/dist"
if command -v sha256sum >/dev/null 2>&1; then sha256sum "$name.zip"; else shasum -a 256 "$name.zip"; fi > "$name.zip.sha256"
echo "dist/$name.zip"
