#!/usr/bin/env bash
set -euo pipefail
scoria_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
scoria_link_dir=''
trap 'if [[ -n "$scoria_link_dir" ]]; then rm -rf -- "$scoria_link_dir"; fi' EXIT
# Some Linux development containers ship the runtime but omit its linker alias.
if [[ "$(uname -s)" == Linux ]] && ! pkg-config --exists xkbcommon-x11; then
  for scoria_runtime in /usr/lib/x86_64-linux-gnu/libxkbcommon-x11.so.0 /usr/lib/aarch64-linux-gnu/libxkbcommon-x11.so.0; do
    if [[ -f "$scoria_runtime" ]]; then
      scoria_link_dir="$(mktemp -d -t scoria-native-link.XXXXXXXX)"
      ln -s -- "$scoria_runtime" "$scoria_link_dir/libxkbcommon-x11.so"
      export LIBRARY_PATH="$scoria_link_dir${LIBRARY_PATH:+:$LIBRARY_PATH}"
      break
    fi
  done
fi
scoria_action="${1:-run}"
if [[ $# -gt 0 ]]; then shift; fi
cd -- "$scoria_root"
cargo +1.100.1 "$scoria_action" --manifest-path rust/app/Cargo.toml "$@"
