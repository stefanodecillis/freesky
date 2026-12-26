#!/usr/bin/env bash
# Runs a command in the FreeSky build container as the current user.
#   scripts/dev.sh [--image base|gnome|kde|hyprland] command...
# Builds the image on first use. Each checkout keeps its own target directory.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
image=base
if [[ ${1:-} == --image ]]; then image=$2; shift 2; fi
[[ $# -gt 0 ]] || { sed -n '2,4p' "$0"; exit 64; }

# A checkout that changes the Dockerfile sets its own name, to leave the others' images alone.
name=${FREESKY_IMAGE:-freesky-dev}
docker image inspect "$name:$image" >/dev/null 2>&1 ||
  docker build -t "$name:$image" --target "$image" -f "$root/docker/dev.Dockerfile" "$root/docker"

cache=${XDG_CACHE_HOME:-$HOME/.cache}/freesky-dev
mkdir -p "$cache/cargo" "$root/target"
# D-Bus refuses to start for a user without a name.
printf 'root:x:0:0:root:/root:/bin/sh\nmessagebus:x:100:101::/nonexistent:/usr/sbin/nologin\ndev:x:%s:%s:dev:/tmp/home:/bin/bash\n' \
  "$(id -u)" "$(id -g)" > "$cache/passwd"

# KWin records the screen only when it renders on a GPU, and Hyprland needs one to start.
gpu=(); node=/dev/dri/renderD128
[[ $image =~ ^(kde|hyprland)$ && -r $node ]] && gpu=(--device "$node" --group-add "$(stat -c %g "$node")")

tty=(); [[ -t 0 && -t 1 ]] && tty=(-it)
exec docker run --rm --init "${tty[@]}" -u "$(id -u):$(id -g)" \
  --cpus "${FREESKY_CPUS:-6}" --memory "${FREESKY_MEMORY:-6g}" --shm-size 512m --ulimit core=0 \
  -v "$root:/src" -v "$cache/cargo:/cargo" -v "$cache/passwd:/etc/passwd:ro" \
  -e HOME=/tmp/home -e CARGO_HOME=/cargo -e CARGO_TERM_COLOR="${CARGO_TERM_COLOR:-auto}" \
  "${gpu[@]}" ${FREESKY_DOCKER_ARGS:-} \
  "$name:$image" bash -c 'mkdir -p -m 700 "$HOME" /tmp/xdg; export XDG_RUNTIME_DIR=/tmp/xdg PATH=/opt/cargo/bin:$PATH; exec "$@"' -- "$@"
