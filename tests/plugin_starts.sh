#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
scratch=$(mktemp -d)
folder="$scratch/a folder with spaces"
cp -r "$root/plugin" "$folder"
export TALK_DATA="$scratch/data"

"$folder/bin/talk" help | grep -q 'talk join'

code=$(printf 'secret' | "$folder/bin/talk" code https://example.org '!room:example.org')
[[ $code == talk1_* ]]

if "$folder/bin/talk" join talk1_broken 2>"$scratch/error"; then exit 1; fi
grep -q 'the code is damaged' "$scratch/error"

"$folder/bin/talk" listen --project "$folder" >"$scratch/heard" &
listener=$!
sleep 3
kill -0 "$listener"
kill "$listener"
[[ ! -s "$scratch/heard" ]]
echo "the plugin's program starts"
