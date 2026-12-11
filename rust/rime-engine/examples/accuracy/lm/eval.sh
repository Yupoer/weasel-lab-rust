#!/bin/bash
# usage: eval.sh <workspace-number> <model.gram> <corpus.tsv> <log> [keys typed after each clause]
L=$(cd "$(dirname "$0")" && pwd)
ws=$L/ws$1
ln -f "$2" $ws/user/lab.gram
rm -rf $ws/user/bo_mixin.userdb
"$L/../../../target/release/examples/accuracy.exe" "C:/Program Files/WeaselRustLab/rime.dll" $(cygpath -m $ws/shared) $(cygpath -m $ws/user) "$(cygpath -m $3)" bo_mixin2 1 deployed "${5:--}" > "$4" 2>&1
echo "$(basename $2) $(basename $3): $(grep -E '^pass 1:' $4)"
