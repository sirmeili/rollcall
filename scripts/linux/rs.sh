#!/bin/bash
# rs.sh <ticket> <worktree> <command...> : run a command in the dev container, in <worktree>/server-rs.
# Volumes: rc306-cargo (shared registry), rc<ticket>-target, rc<ticket>-venv. Files made in the
# container are given back to the host user at the end.
set -u
T=$1; W=$(realpath "$2"); shift 2
MAIN=/home/sirmeili/projects/rollcall
docker run --rm --name "rc$T-$$" \
  -v "$MAIN:$MAIN" -v "$W:$W" -w "$W/server-rs" \
  -v rc306-cargo:/usr/local/cargo/registry -v "rc$T-target:/target" -v "rc$T-venv:/venv" \
  -e INSTA_UPDATE="${INSTA_UPDATE:-no}" -e CI="${CI:-}" \
  rc306-dev bash -c "git config --global --add safe.directory '*'; $*; s=\$?; chown -R $(id -u):$(id -g) '$W' '$MAIN/.git' 2>/dev/null; exit \$s"
