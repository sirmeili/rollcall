#!/bin/bash
# merge-check.sh <part>  : one independent part of the merge check on the integration worktree.
# parts: rust-lint | rust-test | py-lint | py-1..py-4 | web
export MSYS_NO_PATHCONV=1
W=${INTEGRATION:?set it to the full path of the integration worktree, as C:/...}
rust() { docker run --rm --name rc306-$1 -v $W:/repo -v rc445-cargo:/usr/local/cargo/registry -v rc306-$2:/target -v rc306-venv:/venv rc463-dev bash -c "$3"; }
cd $W
case $1 in
rust-lint) rust lint target-lint "cargo fmt --check && cargo clippy --all-targets --locked -j 6 -- -D warnings && cargo deny --locked check && sh dev/refresh-queries.sh --check" ;;
rust-test) rust test target "rm -rf /target/python-server; uv sync --locked --directory ../server -q && cargo nextest run --locked --build-jobs 6 --test-threads 8" ;;
py-lint) cd server && uv sync --locked -q && uv run --no-sync ruff check && uv run --no-sync ruff format --check ;;
py-*) cd server; case $1 in
  py-1) f="$(ls tests/api/requests/test_[a-f]*.py)" ;;
  py-5) f="$(ls tests/api/requests/test_[g-p]*.py)" ;;
  py-6) f="$(ls tests/api/requests/test_[q-z]*.py)" ;;
  py-2) f="tests/api/catalog" ;;
  py-7) f="$(ls tests/api/test_[a-m]*.py)" ;;
  py-3) f="tests/api/mcp_server tests/api/notifications tests/api/phone $(ls tests/api/test_[n-z]*.py)" ;;
  py-4) f="tests --ignore=tests/api" ;; esac
  uv run --no-sync pytest $f --no-cov -q -p no:cacheprovider ;;
web) cd web && npm ci --silent && npm run check && npm run lint && npm run build && npx vitest run ;;
esac 2>&1 | tail -${T:-12}
echo "$1 exit ${PIPESTATUS[0]}"
