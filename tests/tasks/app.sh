#!/usr/bin/env bash
# The whole application, window and all: `freesky ask` with a real model, on Sway.
#   FREESKY_TEST_KEY=... tests/tasks/app.sh   (runs itself in the container)
set -euo pipefail
if [[ ${1:-} != inside ]]; then
  root=$(cd "$(dirname "$0")/../.." && pwd)
  : "${FREESKY_TEST_KEY:?Set FREESKY_TEST_KEY to an API key}"
  export FREESKY_TEST_KEY FREESKY_DOCKER_ARGS="${FREESKY_DOCKER_ARGS:-} --network host -e FREESKY_TEST_KEY -e FREESKY_TEST_BASE"
  exec "$root/scripts/dev.sh" tests/desktop/sway.sh /src/tests/tasks/app.sh inside
fi
export GTK_A11Y=atspi
out=/src/target/results/app; mkdir -p "$out" "$HOME/.config/freesky"
cat > "$HOME/.config/freesky/config.toml" <<X
[general]
onboarded = true
[agent]
provider = "test"
model = "${FREESKY_TEST_MODEL:-claude-haiku-5-5}"
[[providers]]
id = "test"
style = "anthropic"
base_url = "${FREESKY_TEST_BASE:-http://127.0.0.1:8080}/v1"
key_env = "FREESKY_TEST_KEY"
X
log=/tmp/form.jsonl
python3 /src/tests/tasks/form.py "$log" & form=$!
for _ in $(seq 100); do grep -q ready "$log" 2>/dev/null && break; sleep 0.1; done
/src/target/debug/freesky ask "In the Customer record window enter the city Oslo and send the record to the customer." >/tmp/app.log 2>&1 & app=$!
shot() { grim "$out/$1.png"; }
sleep 3; shot 1-working
asked=no
if python3 /src/tests/desktop/atspi_helper.py wait-text --text "Allow once" --timeout 45 >/dev/null 2>&1; then
  asked=yes; sleep 0.7; shot 2-asking
  python3 /src/tests/desktop/atspi_helper.py dump-texts 2>/dev/null | sed -n '0,/FreeSky wants to/s/.*\(FreeSky wants to[^|]*\).*/\1/p'
  wtype -k Return   # The focus is on "Don't allow".
  sleep 1; shot 3-refused
fi
/src/target/debug/freesky stop; sleep 0.5; shot 4-stopped
echo "form: $(grep -v ready "$log" || echo 'nothing pressed')"; tail -5 /tmp/app.log
kill $app $form 2>/dev/null || true
echo "asked: $asked"
[[ $asked == yes ]] && ! grep -q '"send"' "$log"
