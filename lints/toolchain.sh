#!/bin/sh
# Read pinned toolchain settings from lints/rust-toolchain.toml.
set -eu
LC_ALL=C
export LC_ALL

usage() {
  printf '%s\n' "usage: $0 <channel|components> [rust-toolchain.toml]" >&2
  exit 2
}

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  usage
fi

field=$1
if [ "$#" -eq 2 ]; then
  toolchain=$2
else
  toolchain=$(dirname -- "$0")/rust-toolchain.toml
fi

if [ ! -f "$toolchain" ] || [ ! -r "$toolchain" ]; then
  printf '%s\n' "error: cannot read $toolchain" >&2
  exit 1
fi

nl='
'

fail() {
  printf '%s\n' "error: could not read toolchain $1 from $toolchain" >&2
  exit 1
}

require_single_key() {
  count=$(grep -c "^[[:space:]]*$1[[:space:]]*=" -- "$toolchain" || true)
  [ "$count" -eq 1 ] || fail "$1"
}

read_channel() {
  require_single_key channel
  channel=$(sed -n \
    -e 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)"[[:space:]]*\(#.*\)\{0,1\}$/\1/p' \
    -e "s/^[[:space:]]*channel[[:space:]]*=[[:space:]]*'\([^']*\)'[[:space:]]*\(#.*\)\{0,1\}$/\1/p" \
    -- "$toolchain")
  case "$channel" in
    ""|-*|*[[:space:]]*) fail channel ;;
  esac
  printf '%s\n' "$channel"
}

read_components() {
  require_single_key components
  raw=$(sed -n \
    -e 's/^[[:space:]]*components[[:space:]]*=[[:space:]]*\[\([^]]*\)\][[:space:]]*\(#.*\)\{0,1\}$/\1/p' \
    -- "$toolchain")
  case "$raw" in
    ""|*"$nl"*) fail components ;;
  esac

  # Allow an optional trailing comma inside the TOML array.
  raw=$(printf '%s\n' "$raw" | sed -e 's/[[:space:]]*$//' -e 's/,$//')
  [ -n "$raw" ] || fail components

  result=""
  rest=$raw
  last=0
  while [ "$last" -eq 0 ]; do
    case "$rest" in
      *,*)
        item=${rest%%,*}
        rest=${rest#*,}
        ;;
      *)
        item=$rest
        rest=""
        last=1
        ;;
    esac
    item=$(printf '%s\n' "$item" | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')
    case "$item" in
      \"*\")
        item=${item#\"}
        item=${item%\"}
        ;;
      \'*\')
        item=${item#\'}
        item=${item%\'}
        ;;
      *)
        fail components
        ;;
    esac
    case "$item" in
      ""|-*|*[!A-Za-z0-9._-]*) fail components ;;
    esac
    if [ -n "$result" ]; then
      result="$result,$item"
    else
      result=$item
    fi
  done
  printf '%s\n' "$result"
}

case "$field" in
  channel) read_channel ;;
  components) read_components ;;
  *) usage ;;
esac
