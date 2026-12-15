#!/bin/sh
# Build from this directory so Cargo reads the isolated toolchain and linker config.
set -eu
cd "$(dirname "$0")"
channel=$(sed -n \
  -e 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)"[[:space:]]*\(#.*\)\{0,1\}$/\1/p' \
  -e "s/^[[:space:]]*channel[[:space:]]*=[[:space:]]*'\([^']*\)'[[:space:]]*\(#.*\)\{0,1\}$/\1/p" \
  rust-toolchain.toml)
case "$channel" in
  ""|-*|*[[:space:]]*)
    printf '%s\n' "error: could not read toolchain channel from lints/rust-toolchain.toml" >&2
    exit 1
    ;;
esac
exec cargo "+$channel" build --locked --release "$@"
