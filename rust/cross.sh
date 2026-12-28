#!/bin/bash
# Builds the Windows and Linux executables on a Mac, into rust/dist.
# Setup (rustup from Homebrew does not replace the Homebrew rust):
#   brew install rustup
#   /opt/homebrew/opt/rustup/bin/rustup toolchain install stable --profile minimal \
#     --target x86_64-pc-windows-gnullvm,x86_64-unknown-linux-gnu
#   python3 -m venv ~/.local/share/rust-cross
#   ~/.local/share/rust-cross/bin/pip install cargo-zigbuild ziglang
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$(brew --prefix rustup)/bin:$HOME/.local/share/rust-cross/bin:$PATH"
# panic messages contain source paths: keep the user name out of them
export RUSTFLAGS="--remap-path-prefix=$HOME=/home"
build() { cargo-zigbuild zigbuild --release --locked --target "$1"; }
mkdir -p dist
case "${1:-all}" in all|windows)
  # not windows-gnu: there Rust keeps unused functions, which doubles the size
  build x86_64-pc-windows-gnullvm
  cp target/x86_64-pc-windows-gnullvm/release/itscuptime.exe dist/ ;;
esac
case "${1:-all}" in all|linux)
  # glibc 2.31: Ubuntu 20.04, Debian 11 and newer
  build x86_64-unknown-linux-gnu.2.31
  cp target/x86_64-unknown-linux-gnu/release/itscuptime dist/itscuptime-linux ;;
esac
ls -lh dist
