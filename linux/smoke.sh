#!/usr/bin/env bash
# Run in an isolated X display with the package installed.
set -euo pipefail
export HOME="$(mktemp -d)"
export XDG_DATA_HOME="$HOME/data" XDG_CONFIG_HOME="$HOME/config"
unset TOKENRAIL_HOME
export GDK_BACKEND=x11 NO_AT_BRIDGE=1
mkdir -p "$HOME/.claude/projects/demo"
printf '{"type":"assistant","timestamp":"%s","message":{"id":"ci1","model":"claude-smoke","usage":{"input_tokens":1000,"output_tokens":250,"cache_read_input_tokens":300}}}\n' "$(date -u +%FT%TZ)" > "$HOME/.claude/projects/demo/test.jsonl"
tokenrail >"$HOME/app.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; cat "$HOME/app.log"; rm -r "$HOME"' EXIT
timeout 12 xdotool search --sync --onlyvisible --name '^TokenRail$'
for n in {1..20}; do
    if tokenrail status | grep -q '1550 tokens'; then break; fi
    sleep .5
done
tokenrail status | grep '1550 tokens'
test -e "$XDG_DATA_HOME/tokenrail/usage.json"
tokenrail desktop-data | python3 -c 'import json,sys; assert json.load(sys.stdin)["rows"][0]["total"]==1550'
echo '{"minimal":true}' | tokenrail desktop-data apply >/dev/null
echo '{"visibility":{"name":"claude-smoke","show":false}}' | tokenrail desktop-data apply | python3 -c 'import json,sys; d=json.load(sys.stdin); assert not d["rows"] and d["settings"]["minimal"]'
tokenrail status --verbose | grep 'hidden'
echo '{"source":"Manual"}' | tokenrail desktop-data apply >/dev/null
echo '{"edit":{"name":null,"fields":["Budget trial","5","0","0","0","0","0","0","0","1.25"]}}' | tokenrail desktop-data apply | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["rows"][0]["value"] == "25%"'
echo '{"source":"Live"}' | tokenrail desktop-data apply | python3 -c 'import json,sys; assert not json.load(sys.stdin)["rows"]'
kill -0 "$pid"
if grep -E 'Traceback|CRITICAL' "$HOME/app.log"; then exit 1; fi
