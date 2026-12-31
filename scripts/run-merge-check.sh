#!/bin/bash
# run-merge-check.sh [web] : every part, side by side; prints a summary
cd "$(dirname "$0")"; rm -f mc-py-?.log mc-py-lint.log mc-rust-lint.log mc-rust-test.log mc-web.log
bash merge-check.sh py-lint > mc-py-lint.log 2>&1
(bash merge-check.sh rust-lint > mc-rust-lint.log 2>&1; bash merge-check.sh rust-test > mc-rust-test.log 2>&1) &
[ "$1" = web ] && bash merge-check.sh web > mc-web.log 2>&1 &
printf '%s\n' 3 7 5 1 6 4 2 | xargs -P 4 -I{} sh -c "bash merge-check.sh py-{} > mc-py-{}.log 2>&1"
wait
for f in mc-py-?.log mc-py-lint.log mc-rust-lint.log mc-rust-test.log; do echo "$f: $(tail -n 2 $f | tr '\n' ' ')"; done; [ "$1" = web ] && tail -n 6 mc-web.log
exit $(grep -L "exit 0" mc-py-?.log mc-py-lint.log mc-rust-lint.log mc-rust-test.log | wc -l)
