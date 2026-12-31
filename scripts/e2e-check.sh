#!/bin/bash
# Browser tests on the integration worktree: the e2e suite against a dev server in a container,
# and the release specs against the built image. Only touches objects named rc306-* and the
# release stack's own (rollcall-release).
export MSYS_NO_PATHCONV=1
W=${INTEGRATION:?set it to the full path of the integration worktree, as C:/...}; S="$(cd "$(dirname "$0")" && pwd)"
cd $W/web && npm run build > "$S/e2e-build.log" 2>&1 || { echo build failed; exit 1; }
e2e() {
  docker run --rm -d --name rc306-e2e -p 127.0.0.1:8706:8706 -v $W:/repo -v rc445-cargo:/usr/local/cargo/registry -v rc306-target:/target -v rc306-venv:/venv \
   -e COOKIE_SECURE=false -e ADMIN_TOKEN= -e PRINTERS=[] -e MQTT_URL= -e MQTT_USER= -e MQTT_PASSWORD= -e HA_URL= -e HA_TOKEN= -e CATALOG_SYNC=off -e FIREBASE_SERVICE_ACCOUNT= -e SETTINGS_KEY= -e DATABASE_URL=sqlite:////tmp/e2e.db -e WEB_DIR=/repo/web/build \
   rc463-dev sh -ec "cd /repo/server && uv sync --locked -q && sh ../server-rs/dev/run.sh --migrate-only; cd /repo/web && uv run --locked --project ../server python e2e/seed.py sqlite:////tmp/e2e.db; cd /repo/server && exec sh ../server-rs/dev/run.sh --listen 0.0.0.0:8706" || return 1
  for i in $(seq 180); do curl -sf http://127.0.0.1:8706/api/v1/health > /dev/null && break; sleep 2; done
  cat > playwright.rc306.config.ts <<'C'
import base from "./playwright.config";
export default { ...base, webServer: undefined };
C
  E2E_PORT=8706 npx playwright test -c playwright.rc306.config.ts; r=$?
  rm -f playwright.rc306.config.ts; [ $r = 0 ] || docker logs --tail 40 rc306-e2e; docker stop -t 15 rc306-e2e > /dev/null; return $r
}
release() {
  if docker ps -a --format '{{.Names}}' | grep -qx rollcall-candidate; then echo "a test server is here; not run"; return 1; fi
  docker build -q -t rollcall:rc306 $W || return 1
  node e2e/release/stack.ts up rollcall:rc306 && ROLLCALL_EXPECTED_VERSION=dev npm run test:release; r=$?
  [ $r = 0 ] || node e2e/release/stack.ts logs | tail -40; node e2e/release/stack.ts down; return $r
}
(e2e > "$S/e2e.log" 2>&1; echo "e2e exit $?" >> "$S/e2e.log") & (release > "$S/e2e-release.log" 2>&1; echo "release exit $?" >> "$S/e2e-release.log") & wait
tail -n 12 "$S/e2e.log" "$S/e2e-release.log"; grep -q "exit 0" "$S/e2e.log" && grep -q "exit 0" "$S/e2e-release.log"
