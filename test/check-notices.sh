#!/usr/bin/env bash
# Fail when LICENSE-THIRD-PARTY.md or a license text copied into about.hbs no
# longer matches the crates Cargo.lock pins. Run from the repo root after
# `cargo fetch --locked`. Needs cargo-about, jq and curl.
set -euo pipefail

status=0
fail() { echo "::error::$*"; status=1; }

# 1. The committed notices are what cargo-about makes today.
cargo about generate --frozen about.hbs | cmp -s - LICENSE-THIRD-PARTY.md ||
  fail "LICENSE-THIRD-PARTY.md is stale: run cargo about generate about.hbs > LICENSE-THIRD-PARTY.md"

# 2. Each hand-copied text is in about.hbs, byte for byte.
metadata=$(cargo metadata --format-version 1 --locked --offline)
locate() { # sets dir to the source of the one crate named $1 in Cargo.lock
  dir=$(jq -r --arg n "$1" '.packages[] | select(.name == $n) | .manifest_path' <<<"$metadata")
  [[ $dir == */Cargo.toml && $dir != *$'\n'* ]] || { fail "no single $1 in Cargo.lock"; return 1; }
  dir=${dir%/Cargo.toml}
}
hbs=$(<about.hbs)
expect() { # label, text
  [[ -n $2 && $hbs == *"$2"* ]] || fail "about.hbs does not hold $1 as the crate has it"
}
c_header() { # the leading comment of a C file, without its /* * */ marks
  sed -n '1,/^ \*\/$/p' "$1" |
    sed -e '/^\/\*$/d' -e '/^ \*\/$/d' -e 's#^/\* \(.*\) \*/$#\1#' -e 's#^/\* ##' -e 's#^ \*$##' -e 's#^ \* ##'
}

if locate openssl-src; then expect openssl/LICENSE.txt "$(<"$dir/openssl/LICENSE.txt")"; fi
if locate curl-sys; then
  expect curl/COPYING "$(<"$dir/curl/COPYING")"
  expect inet_ntop.c "$(c_header "$dir/curl/lib/curlx/inet_ntop.c")"
  expect inet_pton.c "$(c_header "$dir/curl/lib/curlx/inet_pton.c")"
fi
if locate libz-sys; then expect src/zlib/LICENSE "$(<"$dir/src/zlib/LICENSE")"; fi
if locate faster-hex; then
  for f in "$dir"/LICENSE-THIRD-PARTY/*; do expect "faster-hex's ${f##*/}" "$(<"$f")"; done
fi

# 3. Warn when the pinned Rust links a musl other than the one about.hbs quotes.
musl_quoted=1.2.5
commit=$(rustc -Vv | sed -n 's/^commit-hash: //p')
url=https://raw.githubusercontent.com/rust-lang/rust/$commit/src/ci/docker/scripts/musl-toolchain.sh
if musl=$(curl -fsSL "$url" | grep -o 'MUSL_VER=[0-9.]*' | sort -u); then
  [[ $musl == "MUSL_VER=$musl_quoted" ]] ||
    echo "::warning::Rust $commit builds musl ${musl//MUSL_VER=/}, but about.hbs quotes musl $musl_quoted"
else
  echo "::warning::could not read the musl version from $url"
fi

exit "$status"
