#!/usr/bin/env bash
# Run at repository root. A full history or the baseline commit is needed.
set -eu
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git show 820a827b14d4bc5a235f779f17af4ad10d4b6e00:crates/linear-render/src/dissolve.rs > "$work/old.rs"
cp crates/linear-render/src/dissolve.rs "$work/new.rs"
cp docs/bench-av/compare.rs.in "$work/main.rs"
cargo build --locked -p douno-linear-render --message-format=json > "$work/build.jsonl"
artifact() {
 python3 - "$work/build.jsonl" "$1" <<'PY'
import sys,json
matches=[]
for line in open(sys.argv[1]):
    item=json.loads(line)
    if item.get("target",{}).get("name")==sys.argv[2]:
        matches.extend(name for name in item.get("filenames",[]) if name.endswith(".rlib"))
print(matches[-1])
PY
}
render=$(artifact douno_linear_render)
rustc --edition=2021 -Awarnings -O -L "dependency=$(dirname "$(artifact douno_core)")" \
 --extern "douno_core=$(artifact douno_core)" --extern "serde=$(artifact serde)" \
 --extern "douno_linear_render=$render" "$work/main.rs" -o "$work/compare"
"$work/compare"
