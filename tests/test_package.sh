#!/bin/sh
# Tests the package for crates.io: makes it, unpacks it outside the repository, so
# that a file missing from it is noticed, installs mpdf from it, and starts and
# verifies a new paper. It publishes nothing. Extra arguments go to `cargo install`.
#
# usage: [TOOLCHAIN=DIR] tests/test_package.sh [--debug]
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

cd "$here/rust"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
toolchain=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
target=${CARGO_TARGET_DIR:-$here/rust/target}
cargo package --locked --no-verify ${ALLOW_DIRTY:+--allow-dirty}
tar -xzf "$target/package/merklepdf-$version.crate" -C "$work"
cd "$work"
RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-$toolchain} CARGO_TARGET_DIR=$target/from-package \
    cargo install --locked --path "merklepdf-$version" --root "$work/installed" "$@"
case $("$work/installed/bin/mpdf" --version) in
"mpdf $version "*) ;;
*) echo "test_package: wrong version" >&2; exit 1 ;;
esac
sh "$here/tests/test_release.sh" "$work/installed/bin/mpdf"
echo "test_package: OK"
