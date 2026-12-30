#!/usr/bin/env bash
# Sets the version of FreeSky: scripts/set-version.sh 0.1.1. Everything else reads it from Cargo.toml.
set -euo pipefail
cd "$(dirname "$0")/.."
version=${1:?"Which version? For example 0.1.1"}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo "$version is not a version like 0.1.1." >&2; exit 64; }
python3 - "$version" <<'PY'
import re, sys
from pathlib import Path

version = sys.argv[1]
cargo = Path("Cargo.toml")
text = cargo.read_text()
old = re.search(r'^version = "(.+)"$', text, re.M)[1]
cargo.write_text(re.sub(r'^version = ".+"$', f'version = "{version}"', text, count=1, flags=re.M))
lock = Path("Cargo.lock")
packages, changed = re.subn(rf'(name = "freesky-[\w-]+"\nversion = "){re.escape(old)}"', rf'\g<1>{version}"', lock.read_text())
if not changed:
    sys.exit("Cargo.lock has no package of ours.")
lock.write_text(packages)
PY
