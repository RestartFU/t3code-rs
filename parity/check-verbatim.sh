#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
commit=$(cat "$root/UPSTREAM")
upstream=$(curl -fsSL "https://raw.githubusercontent.com/pingdotgg/t3code/$commit/packages/shared/src/socketFrameParts.ts")
ours="$root/parity/socket-frame-parts/socketFrameParts.ts"
status=0
for symbol in "function parseSocketAckWindow" "function isSurrogatePairAt" "const PART_PREFIX" "const SOCKET_FRAME_PART_BYTES" "const MAX_SOCKET_ACK_WINDOW"; do
  extract() {
    awk -v s="$symbol" '
      index($0, s) { on = 1; fn = (s ~ /^function/) }
      on { print }
      on && fn && /^}/ { exit }
      on && !fn && /;$/ { exit }'
  }
  if [ "$(printf '%s\n' "$upstream" | extract)" != "$(extract < "$ours")" ]; then
    echo "drift: $symbol differs from upstream $commit" >&2
    status=1
  fi
done
body() { awk '/^export function splitSocketFrame/ { on = 1 } on { print } on && /^}/ { exit }'; }
normalize() { sed -e 's/Arr.NonEmptyReadonlyArray<string>/ReadonlyArray<string>/' -e 's/return Arr.append(parts, frame.slice(start));/parts.push(frame.slice(start));\n  return parts;/'; }
if [ "$(printf '%s\n' "$upstream" | body | normalize)" != "$(body < "$ours")" ]; then
  echo "drift: splitSocketFrame differs from upstream $commit" >&2
  status=1
fi
exit "$status"
