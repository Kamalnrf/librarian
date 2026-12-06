#!/usr/bin/env bash
# Runs the relay on an empty data folder and checks the store, the eight operations, the guard,
# covers and both MCP transports against real files. Prints one line per check; exits 1 on any failure.
# Build the relay first with `cargo build`, then run `tests/relay-check.sh`. Needs curl and jq.
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN=${BIN:-${CARGO_TARGET_DIR:-$ROOT/target}/debug/librarian}
FIX=$ROOT/tests/fixtures
[ -x "$BIN" ] || { echo "No relay at $BIN. Build it with: cargo build"; exit 1; }
D=/tmp/lib-check; PORT=7790; URL=http://127.0.0.1:$PORT
export LIBRARIAN_DATA=$D/data LIBRARIAN_URL=$URL
L="$BIN"
fails=0
ok()   { echo "ok    $1"; }
bad()  { echo "FAIL  $1"; echo "      $2" | head -c 600; echo; fails=$((fails+1)); }
# has <name> <needle> <haystack>   /   hasnt <name> <needle> <haystack>
has()   { if grep -qF -- "$2" <<<"$3"; then ok "$1"; else bad "$1" "wanted: $2 | got: $3"; fi; }
hasnt() { if grep -qF -- "$2" <<<"$3"; then bad "$1" "did not want: $2 | got: $3"; else ok "$1"; fi; }
eq()    { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted: $2 | got: $3"; fi; }
start() { "$BIN" serve --port $PORT --owner kamal ${1:-} >>$D/relay.log 2>&1 & RELAY=$!; for _ in $(seq 50); do curl -s -o /dev/null $URL/ && break; sleep 0.1; done; }
stop()  { kill $RELAY 2>/dev/null; wait $RELAY 2>/dev/null; }
trap 'stop' EXIT

rm -rf $D; mkdir -p $D/out; start
KEY=$(cat $D/data/key); AUTH="Authorization: Bearer $KEY"
eq "the key file is readable by its owner only" "600" "$(stat -c %a $D/data/key)"

echo "-- who may call"
eq "no key is refused"            401 "$(curl -s -o /dev/null -w '%{http_code}' $URL/api/status)"
eq "the key is accepted"          200 "$(curl -s -o /dev/null -w '%{http_code}' -H "$AUTH" $URL/api/status)"
eq "a wrong key is refused"       401 "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer ${KEY/[0-9a-f]/x}" $URL/api/status)"
eq "another host name is refused" 403 "$(curl -s -o /dev/null -w '%{http_code}' -H "$AUTH" -H 'Host: evil.example' $URL/api/status)"
eq "another page's origin is refused" 403 "$(curl -s -o /dev/null -w '%{http_code}' -H "$AUTH" -H 'Origin: https://evil.example' -X POST $URL/api/delete -d '{"id":2}' -H 'content-type: application/json')"
eq "its own origin is accepted"   200 "$(curl -s -o /dev/null -w '%{http_code}' -H "$AUTH" -H "Origin: $URL" $URL/api/status)"
eq "MCP needs the key too"        401 "$(curl -s -o /dev/null -w '%{http_code}' -X POST $URL/mcp -d '{}')"

echo "-- bytes of any size"
# Made here rather than kept with the fixtures: 9.5 MiB of random bytes, which no block can share.
BIG=$D/big/big.bin; mkdir -p $D/big; head -c 9961472 /dev/urandom > $BIG
SUM=$(sha256sum $BIG | cut -d' ' -f1)
has "a 9.5 MiB file goes up in 3 blocks" "sent 3 of 3 blocks" "$($L put $BIG --to /Stuff 2>&1)"
$L get /Stuff/big.bin --out $D/out/big.bin 2>/dev/null
eq "it comes back byte for byte" "$SUM" "$(sha256sum $D/out/big.bin | cut -d' ' -f1)"
has "putting it again sends nothing" "already there" "$($L put $BIG --to /Stuff 2>&1)"
ID=$(curl -s -H "$AUTH" "$URL/api/resolve?path=/Stuff/big.bin" | jq .id)
# 12 bytes across the first block boundary, and the last 5 bytes
eq "a range across a block boundary" "$(dd if=$BIG bs=1 skip=4194298 count=12 2>/dev/null | sha256sum)" "$(curl -s -H "$AUTH" -H 'Range: bytes=4194298-4194309' $URL/api/file/$ID | sha256sum)"
eq "a range from the end"            "$(tail -c 5 $BIG | sha256sum)" "$(curl -s -H "$AUTH" -H 'Range: bytes=-5' $URL/api/file/$ID | sha256sum)"
has "a range answers 206 with its span" "content-range: bytes 4194298-4194309/9961472" "$(curl -s -D- -o /dev/null -H "$AUTH" -H 'Range: bytes=4194298-4194309' $URL/api/file/$ID | tr 'A-Z' 'a-z')"
# An interrupted upload: two of three blocks arrive, then the put runs.
head -c 9961472 /dev/urandom > $D/out/resume.bin
for i in 0 1; do dd if=$D/out/resume.bin bs=4194304 skip=$i count=1 2>/dev/null > $D/out/blk; curl -s -o /dev/null -X PUT -H "$AUTH" --data-binary @$D/out/blk $URL/api/blocks/$(sha256sum $D/out/blk | cut -d' ' -f1); done
has "an interrupted upload sends only what is missing" "sent 1 of 3 blocks" "$($L put $D/out/resume.bin --to /Stuff 2>&1)"
has "a block that does not match its name is refused" "do not hash" "$(curl -s -X PUT -H "$AUTH" --data-binary 'hello' $URL/api/blocks/$SUM)"
has "a version cannot name a block that never arrived" "has not been uploaded" "$(curl -s -H "$AUTH" -H 'content-type: application/json' $URL/api/commit -d "{\"path\":\"/x.bin\",\"blocks\":[\"$(printf 0%.0s $(seq 64))\"]}")"
: > $D/out/empty.txt
has "an empty file is a file" "Added /Stuff/empty.txt (0 B)" "$($L put $D/out/empty.txt --to /Stuff 2>&1)"

echo "-- write, versions, conflicts"
has "a write with no path lands in the Inbox under its first line" "Saved /Inbox/goa-trip-budget.md as version" "$($L --agent Amp write $'# Goa trip budget\n\nFlights 18000\nStay 22000\n')"
has "the same title again takes a free name" "/Inbox/goa-trip-budget 2.md" "$($L --agent Amp write $'# Goa trip budget\n\nA second, different note\n')"
has "first write to a path" "Saved /Plans/plan.md as version" "$($L write 'alpha plan' --path /Plans/plan.md)"
V1=$($L read /Plans/plan.md | sed -n 's/^Version \([0-9]*\),.*/\1/p')
OUT=$($L --agent Codex write 'beta plan' --path /Plans/plan.md 2>&1)
has "a write without a base is refused and names the newest version" "has a newer version, $V1" "$OUT"
has "the file is unchanged after the refusal" "alpha plan" "$($L read /Plans/plan.md)"
has "a write on the newest version is accepted" "Saved /Plans/plan.md as version" "$($L --agent Codex write 'beta plan' --path /Plans/plan.md --base $V1)"
has "a write on the old version is refused" "has a newer version" "$($L write 'gamma plan' --path /Plans/plan.md --base $V1 2>&1)"
has "the same content again adds no version" "already has exactly this content" "$($L write 'beta plan' --path /Plans/plan.md)"
H=$($L history /Plans/plan.md)
has "history has both versions" "2 versions" "$H"
has "history names the agent" "Codex (agent)" "$H"
has "history names the person" "| kamal |" "$H"
has "restore makes the old content current as a new version" "now has the content of version $V1" "$($L restore /Plans/plan.md --version $V1)"
has "read shows the restored content" "alpha plan" "$($L read /Plans/plan.md)"
has "the old version stays readable" "beta plan" "$($L read /Plans/plan.md --version $((V1+1)))"
has "history now has three versions" "3 versions" "$($L history /Plans/plan.md)"
has "a path with .. is refused" "not a usable name" "$($L write x --path '/Plans/../escape.md' 2>&1)"

echo "-- move, delete, restore"
has "move into a folder keeps the name" "Moved /Inbox/goa-trip-budget.md to /Goa trip/goa-trip-budget.md" "$($L move /Inbox/goa-trip-budget.md '/Goa trip/')"
has "rename" "to /Goa trip/budget.md" "$($L move '/Goa trip/goa-trip-budget.md' '/Goa trip/budget.md')"
has "a taken name is refused" "already has an item named" "$($L move /Plans/plan.md /Stuff/big.bin 2>&1)"
has "a folder cannot move into itself" "cannot move into itself" "$($L move /Plans /Plans/inner/Plans 2>&1)"
has "the Inbox cannot be deleted" "cannot be deleted" "$($L delete /Inbox 2>&1)"
has "search finds text before the delete" "/Goa trip/budget.md" "$($L search flights)"
has "delete a folder" "Deleted /Goa trip and the 1 item in it" "$($L delete '/Goa trip')"
hasnt "a deleted folder leaves the list" "Goa trip" "$($L list /)"
has "search no longer finds what was in it" "Nothing matches" "$($L search flights)"
hasnt "nor does the list of recent files" "budget.md" "$(curl -s -H "$AUTH" $URL/api/recent | jq -r '.[].path')"
has "restore brings the folder back" "Brought back /Goa trip" "$($L restore '/Goa trip')"
has "with what was in it" "budget.md" "$($L list '/Goa trip')"
has "and search finds it again" "/Goa trip/budget.md" "$($L search flights)"

echo "-- recent"
$L write "newest" --path /Plans/newest.md >/dev/null
R=$(curl -s -H "$AUTH" $URL/api/recent)
eq "the file written last is first, with its path" "/Plans/newest.md" "$(jq -r '.[0].path' <<<"$R")"
eq "at most five, files only, newest first" "true" "$(jq 'length <= 5 and all(.[]; .kind == "file") and ([.[].mtime] == ([.[].mtime] | sort | reverse))' <<<"$R")"
has "what was brought back is among them again" "/Goa trip/budget.md" "$(jq -r '.[].path' <<<"$R")"
eq "recent needs the key" 401 "$(curl -s -o /dev/null -w '%{http_code}' $URL/api/recent)"

echo "-- text of real files, and search"
$L put $FIX/rfc9728.pdf $FIX/librarian-prd.md $FIX/sideways.jpg $FIX/badge.png $FIX/clip.mov --to /Real >/dev/null 2>&1
for _ in $(seq 100); do $L search 'protected resource metadata' | grep -q rfc9728 && break; sleep 0.2; done
S=$($L search 'protected resource metadata')
has "search reaches the text inside a PDF" "/Real/rfc9728.pdf" "$S"
has "with an excerpt" "  > " "$S"
has "a word's beginning is enough" "/Real/librarian-prd.md" "$($L search 'tailsc notariz')"
hasnt "every word must match" "librarian-prd" "$($L search 'tailscale zzzxqj')"
has "search by file name" "/Real/sideways.jpg" "$($L search sideways)"
hasnt "search inside one folder stays there" "/Real/" "$($L search plan --path /Plans)"
R=$($L read /Real/rfc9728.pdf)
has "read returns a PDF's text" "OAuth 2.0 Protected Resource Metadata" "$R"
has "long text comes in pages" "Ask for page 2 to continue" "$R"
R2=$($L read /Real/rfc9728.pdf --page 2)
has "page 2 says where it is" "Page 2 of " "$R2"
# The line that ends page 1 must not come again on page 2, and page 2 must start with new text.
hasnt "page 2 continues after page 1 instead of repeating it" "$(grep -v '^$' <<<"$R" | tail -4 | head -1)" "$R2"
eq "a page of read fits an agent's context" "1" "$([ ${#R} -lt 17500 ] && echo 1 || echo "${#R} chars")"
has "read on a photo gives details and the way to fetch it" "librarian get '/Real/sideways.jpg'" "$($L read /Real/sideways.jpg)"
has "list shows kinds and sizes" "| clip.mov | video/quicktime | 311 KB |" "$($L list /Real)"

printf 'export const x: number = 1\n' > $D/out/stack.ts; printf 'package main\n' > $D/out/main.go; head -c 2000 /dev/urandom > $D/out/voice.m4a; $L put $D/out/stack.ts $D/out/main.go $D/out/voice.m4a --to /Code >/dev/null
CODE=$($L list /Code)
has "a TypeScript file is text, not a video" "| stack.ts | text/typescript |" "$CODE"
has "an .m4a file has the type the Mac's players play" "| voice.m4a | audio/mp4 |" "$CODE"
has "an unknown extension with text inside is text" "| main.go | text/plain |" "$CODE"
has "and its text is searchable" "/Code/stack.ts" "$($L search 'export const')"
echo "-- covers"
cov() { curl -s -H "$AUTH" -o $D/out/$2 -w '%{http_code}' $URL/api/cover/$(curl -s -H "$AUTH" "$URL/api/resolve?path=$1" | jq .id); }
eq "a photo has a cover"  200 "$(cov /Real/sideways.jpg cover-photo.jpg)"
eq "a photo stored sideways is turned upright" "640x427" "$(magick identify -format '%wx%h' $D/out/cover-photo.jpg)"
eq "a PDF has a cover"    200 "$(cov /Real/rfc9728.pdf cover-pdf.jpg)"
eq "a video has a cover"  200 "$(cov /Real/clip.mov cover-video.jpg)"
eq "a transparent PNG has a cover" 200 "$(cov /Real/badge.png cover-png.jpg)"
eq "transparency is drawn over white, not black" "white" "$(magick $D/out/cover-png.jpg -format '%[pixel:p{5,5}]' info: | sed 's/srgb(255,255,255)/white/')"
eq "a text file has no drawn cover" 404 "$(cov /Real/librarian-prd.md cover-none)"
eq "a random binary has no cover" 404 "$(cov /Stuff/big.bin cover-none)"

echo "-- what a stored file may do in a browser"
printf '<script>fetch("/api/delete",{method:"POST"})</script>' > $D/out/page.html; $L put $D/out/page.html --to /Stuff >/dev/null
HID=$(curl -s -H "$AUTH" "$URL/api/resolve?path=/Stuff/page.html" | jq .id)
HH=$(curl -s -D- -o /dev/null -H "$AUTH" $URL/api/file/$HID | tr 'A-Z' 'a-z')
has "stored HTML is served as plain text" "content-type: text/plain" "$HH"
has "and sandboxed"                       "content-security-policy: sandbox" "$HH"

echo "-- agents have their owner's access"
has "an agent writes" "Saved /Plans/agent.md" "$($L --agent Amp write 'from an agent' --path /Plans/agent.md 2>&1)"
has "an agent reads" "alpha plan" "$($L --agent Amp read /Plans/plan.md)"
has "an agent fetches bytes" "alpha plan" "$($L --agent Amp get /Plans/plan.md --out - 2>&1)"
has "its version carries its name" "Amp" "$($L history /Plans/agent.md)"
has "an agent deletes" "Deleted" "$($L --agent Amp delete /Plans/agent.md 2>&1)"
has "the person can still write" "Saved /Plans/mine.md" "$($L write 'mine' --path /Plans/mine.md)"
hasnt "status reports no agents setting" '"agents"' "$(curl -s -H "$AUTH" $URL/api/status)"
hasnt "nor does a folder" '"agents"' "$(curl -s -H "$AUTH" $URL/api/folder/1)"
eq "there is no setting to change" 404 "$(curl -s -o /dev/null -w '%{http_code}' -H "$AUTH" -H 'content-type: application/json' -X POST $URL/api/agents -d '{"agents":"none"}')"
has "the CLI has no agents command" "unrecognized subcommand" "$($L agents read 2>&1)"

echo "-- MCP over stdio"
mcp() { # one line of JSON-RPC per argument, then the replies
  { for m in "$@"; do echo "$m"; sleep 0.4; done; sleep 0.6; } | timeout 10 "$BIN" mcp 2>$D/mcp.err
}
INIT='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","title":"Claude Code","version":"9.9"}}}'
READY='{"jsonrpc":"2.0","method":"notifications/initialized"}'
OUT=$(mcp "$INIT" "$READY" '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"write","arguments":{"content":"# Notes from stdio\n\nhello"}}}' \
  '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"write","arguments":{"content":"again","path":"/Plans/plan.md"}}}')
TOOLS=$(jq -rs '.[] | select(.id==2) | [.result.tools[].name] | sort | join(" ")' <<<"$OUT")
eq "the eight tools are listed" "delete history list move read restore search write" "$TOOLS"
eq "read-only tools say so" "history list read search" "$(jq -rs '.[] | select(.id==2) | [.result.tools[] | select(.annotations.readOnlyHint==true) | .name] | sort | join(" ")' <<<"$OUT")"
eq "only delete is marked destructive" "delete" "$(jq -rs '.[] | select(.id==2) | [.result.tools[] | select(.annotations.destructiveHint==true) | .name] | join(" ")' <<<"$OUT")"
eq "write requires only content" '["content"]' "$(jq -cs '.[] | select(.id==2) | .result.tools[] | select(.name=="write") | .inputSchema.required' <<<"$OUT")"
has "a tool call over stdio writes to the Inbox" "Saved /Inbox/notes-from-stdio.md" "$(jq -rs '.[] | select(.id==3) | .result.content[0].text' <<<"$OUT")"
eq "a refused write is an error result, with the reason" "true has a newer version" "$(jq -rs '.[] | select(.id==4) | "\(.result.isError) \(.result.content[0].text)"' <<<"$OUT" | grep -o 'true\|has a newer version' | tr '\n' ' ' | sed 's/ $//')"
has "what it added is recorded under the agent's own name" "Claude Code (agent)" "$($L history /Inbox/notes-from-stdio.md)"

echo "-- MCP over HTTP"
hmcp() { curl -s -H "$AUTH" -H 'content-type: application/json' -H 'accept: application/json, text/event-stream' "$@" $URL/mcp; }
SID=$(hmcp -D- -o /dev/null -d "${INIT/claude-code/remote-agent}" | tr -d '\r' | sed -n 's/^[Mm]cp-[Ss]ession-[Ii]d: //p')
hmcp -H "mcp-session-id: $SID" -d "$READY" >/dev/null
OUT=$(hmcp -H "mcp-session-id: $SID" -d '{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"list","arguments":{"path":"/Plans"}}}')
has "a tool call over HTTP lists a folder" "plan.md" "$(sed -n 's/^data: //p' <<<"$OUT" | jq -r 'select(.id==5) | .result.content[0].text')"

echo "-- the journal devices will follow"
LAST=$(curl -s -H "$AUTH" $URL/api/status | jq .seq)
eq "asking after the last-but-one number returns only the last change" "$LAST" "$(curl -s -H "$AUTH" "$URL/api/journal?after=$((LAST-1))" | jq -r 'map(.seq|tostring) | join(",")')"
eq "the journal is in order from the start" "true" "$(curl -s -H "$AUTH" "$URL/api/journal?after=0" | jq '(.[0].seq == 1) and (map(.seq) == (map(.seq) | sort))')"
echo "-- the library is its folder"
BEFORE=$($L list /Real; $L history /Plans/plan.md; $L search flights)
stop; rm -f $D/data/libraries/personal/index.db*; start
has "a deleted index is rebuilt from the stored files" "/Real/rfc9728.pdf" "$(for _ in $(seq 60); do $L search 'protected resource metadata' | grep rfc9728 && break; sleep 0.3; done)"
stop; cp -r $D/data $D/moved; LIBRARIAN_DATA=$D/moved; start
eq "a copy of the data folder is the same library, with its history" "$BEFORE" "$($L list /Real; $L history /Plans/plan.md; $L search flights)"
$L get /Stuff/big.bin --out $D/out/moved.bin 2>/dev/null
eq "and the same bytes" "$SUM" "$(sha256sum $D/out/moved.bin | cut -d' ' -f1)"

echo; [ $fails = 0 ] && echo "all checks passed" || { echo "$fails checks failed"; exit 1; }
