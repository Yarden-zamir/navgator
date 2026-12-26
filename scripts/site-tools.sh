#!/usr/bin/env bash
# Put wasm-bindgen and wasm-opt for scripts/build-site.sh into a folder. It is
# for the Linux runners; on a Mac, take them from Homebrew or their releases.
#
#   scripts/site-tools.sh <folder>
set -euo pipefail

to="${1:?a folder is required}"
mkdir -p "$to"

get() { # address, SHA-256, name of the program
    local work
    work="$(mktemp -d)"
    curl -fsSL --retry 3 -o "$work/file.tar.gz" "$1"
    echo "$2  $work/file.tar.gz" | sha256sum --check --quiet
    tar -C "$work" -xzf "$work/file.tar.gz"
    find "$work" -type f -name "$3" -exec cp {} "$to/" \;
    rm -rf "$work"
    "$to/$3" --version
}

get https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-x86_64-unknown-linux-musl.tar.gz \
    9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f wasm-bindgen
get https://github.com/WebAssembly/binaryen/releases/download/version_134.a/binaryen-version_134.a-x86_64-linux.tar.gz \
    1d36402f83ccef82f7d53ed5cc4a1f55b73b4e9e141e469397cdcdc33d46f6dd wasm-opt
