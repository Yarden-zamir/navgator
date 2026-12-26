#!/usr/bin/env bash
# Build the website with the demo into site/dist.
#
#   scripts/build-site.sh          everything
#   scripts/build-site.sh --page   only the page; keeps the demo that is there
#
# Needs Rust with the target wasm32-unknown-unknown, wasm-bindgen in the
# version of demo/page/Cargo.toml, and wasm-opt from binaryen.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
cd "$root"
dist="$root/site/dist"
assets="$dist/demo/assets"

demo() {
    local wanted have wasm work hash
    wanted="$(sed -n 's/^wasm-bindgen = "=\(.*\)"/\1/p' demo/page/Cargo.toml)"
    have="$(wasm-bindgen --version | awk '{ print $2 }')"
    [ "$wanted" = "$have" ] || {
        echo "wasm-bindgen is $have, but the demo needs $wanted" >&2
        exit 1
    }
    cargo build --profile web --package navgator-page --target wasm32-unknown-unknown
    wasm="$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')/wasm32-unknown-unknown/web/navgator_page.wasm"
    work="$(mktemp -d)"
    wasm-bindgen --target web --no-typescript --out-dir "$work" "$wasm"
    # --all-features would make a file that no browser loads.
    wasm-opt -Oz --strip-debug --strip-producers --enable-bulk-memory --enable-bulk-memory-opt \
        --enable-nontrapping-float-to-int --enable-sign-ext \
        --enable-mutable-globals --enable-reference-types --enable-multivalue \
        --enable-simd -o "$work/small.wasm" "$work/navgator_page_bg.wasm"
    # A name changes with its content, so a browser may keep both forever.
    # Hosts differ in what they compress, so the page unpacks it by itself.
    hash="$(cat "$work/small.wasm" "$work/navgator_page.js" | shasum -a 256 | cut -c1-12)"
    rm -rf "$assets"
    mkdir -p "$assets"
    gzip -9 -n -c "$work/small.wasm" >"$assets/navgator-$hash.wasm.gz"
    cp "$work/navgator_page.js" "$assets/navgator-$hash.js"
    rm -rf "$work"
}

page() {
    local file name
    mkdir -p "$dist/demo"
    (cd site && tar -cf - --exclude ./dist .) | tar -C "$dist" -xf -
    # The logos in the app are those of the made-up websites.
    for file in demo/src/page/logos/*.svg; do
        cp "$file" "$dist/demo/sites/$(basename "$file" .svg)/icon.svg"
    done
    # The colors of the page are those of the app.
    cargo run --quiet --package navgator-demo --example theme-css >"$dist/themes.css"
    file="$(cd "$assets" && echo navgator-*.js)"
    name="${file%.js}"
    [ "$name" != 'navgator-*' ] || {
        echo "There is no demo yet. Run scripts/build-site.sh without --page." >&2
        exit 1
    }
    sed "s/NAVGATOR/$name/g" site/demo/index.html >"$dist/demo/index.html"
}

[ "${1:-}" = --page ] || demo
page
echo "Built $dist"
du -h "$assets"/* | sed "s|$root/||"
