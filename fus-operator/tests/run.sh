#!/usr/bin/env bash
# Builds the operator reply code on the PC and compares its output with
# replies.txt, then checks that the two operator hex files match. No board
# needed.
set -euo pipefail

cd "$(dirname "$0")"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT

"${CXX:-g++}" -std=c++20 -Wall -Wextra -Werror test_replies.cpp -o "$out/test_replies"
"$out/test_replies" > "$out/replies.txt"
diff -u replies.txt "$out/replies.txt"
echo "operator replies: OK"

# wb55_operator_no_end.hex is wb55_operator.hex without its end-of-file record.
stack_dir=../../wireless_stack
[ "$(tail -n 1 "$stack_dir/wb55_operator.hex" | tr -d '\r')" = ":00000001FF" ]
head -n -1 "$stack_dir/wb55_operator.hex" | cmp - "$stack_dir/wb55_operator_no_end.hex"
echo "operator hex files: OK"
