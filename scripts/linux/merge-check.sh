#!/bin/bash
# merge-check.sh <worktree> [web] : the merge check of the integration worktree, coverage off.
# Rust lint, then Rust tests, then the Python lint and suite (serial: 4 cores, 11 GB). Logs beside this script.
D=$(dirname "$(realpath "$0")"); W=$(realpath "$1"); R="$D/rs.sh"; L=$D/logs; mkdir -p $L; rm -f $L/mc-*.log
bash $R 306 $W "cargo fmt --check && cargo clippy --all-targets --locked -j 3 -- -D warnings && cargo deny --locked check && sh dev/refresh-queries.sh --check" > $L/mc-rust-lint.log 2>&1; echo "rust-lint exit $?" >> $L/mc-rust-lint.log
bash $R 306 $W "rm -rf /target/python-server; uv sync --locked --directory ../server -q && cargo nextest run --locked --build-jobs 3 --test-threads 4" > $L/mc-rust-test.log 2>&1; echo "rust-test exit $?" >> $L/mc-rust-test.log
bash $R 306 $W "cd ../server && uv sync --locked -q && uv run --no-sync ruff check && uv run --no-sync ruff format --check && uv run --no-sync pytest --no-cov -q -p no:cacheprovider" > $L/mc-py.log 2>&1; echo "py exit $?" >> $L/mc-py.log
[ "${2:-}" = web ] && { (cd $W/web && npm ci --silent && npm run check && npm run lint && npm run build && npx vitest run) > $L/mc-web.log 2>&1; echo "web exit $?" >> $L/mc-web.log; }
for f in $L/mc-*.log; do echo "$(basename $f): $(tail -n 3 $f | tr '\n' ' ')"; done
! grep -L "exit 0" $L/mc-*.log | grep -q .
