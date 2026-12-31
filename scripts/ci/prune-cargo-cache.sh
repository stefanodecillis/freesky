#!/usr/bin/env bash
# Drops workspace build outputs so the Actions cache holds only third-party dependencies.
set -euo pipefail

rm -rf target/tmp target/release target/*/incremental target/*/examples macos/.build/FreeSky.app macos/.build/release
for dir in crates/*; do
  [[ -d "$dir" ]] || continue
  crate=$(basename "$dir")
  lib=${crate//-/_}
  rm -rf target/*/build/"$crate" target/*/deps/"$lib"* target/*/deps/"$crate"* target/*/"lib$lib".*
done
rm -rf target/*/freesky target/*/freesky.d
