#!/usr/bin/env bash
# Runs tasks with a real model in a headless desktop session. Costs money.
#   FREESKY_TEST_KEY=... [FREESKY_TEST_BASE=http://host:port] tests/tasks/run.sh [--desktop sway|gnome|kde] [--beside] [run.py options]
# With --beside, somebody types in another window all the time.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
desktop=sway
if [[ ${1:-} == --desktop ]]; then desktop=$2; shift 2; fi
beside=(); if [[ ${1:-} == --beside ]]; then beside=(/src/tests/desktop/beside.py); shift; fi
: "${FREESKY_TEST_KEY:?Set FREESKY_TEST_KEY to an API key}"
export FREESKY_TEST_KEY
image=base; [[ $desktop == sway ]] || image=$desktop
# The key goes in through the environment, so it is in no command line and no file.
export FREESKY_DOCKER_ARGS="${FREESKY_DOCKER_ARGS:-} --network host -e FREESKY_TEST_KEY -e FREESKY_TEST_BASE -e FREESKY_TEST_LIVE_MODEL -e FREESKY_TASK=/src/target/debug/examples/task"
exec "$root/scripts/dev.sh" --image "$image" "tests/desktop/$desktop.sh" "${beside[@]}" python3 /src/tests/tasks/run.py "$@"
