#!/bin/sh
# Build from this directory so Cargo reads the isolated toolchain and linker config.
set -eu
cd "$(dirname "$0")"
channel=$(./toolchain.sh channel)
exec cargo "+$channel" build --locked --release "$@"
