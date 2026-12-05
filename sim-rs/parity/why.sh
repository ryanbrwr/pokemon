#!/bin/sh
# usage: why.sh oracle.jsonl rust.jsonl cases.jsonl ID...  -> first divergence + case units for each id
O=$1; R=$2; C=$3; shift 3
for id in "$@"; do
  python3 "$(dirname "$0")/compare.py" <(grep "\"$id\"" "$O") <(grep "\"$id\"" "$R") --show=1 2>&1 | grep FAIL
  grep "\"$id\"" "$C" | python3 -c "
import json,sys
c=json.loads(sys.stdin.read())
for s in ('blue','red'):
    print('   ',s,' '.join(u['name']+(str(u['items']) if u['items'] else '') for u in c[s]['units']), c[s].get('items') or '')"
done
