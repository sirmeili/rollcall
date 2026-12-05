from pathlib import Path

import pytest
from scope_repo import ScopeRepo

CHECKLIST = """\
# Release checklist

**Setup**

1. `[either]` Pair the phone with a code.
5. `[either]` Encrypted storage: only hex values.

**Scanning**

2. `[either]` Tap a spool: the card shows it.
6. Retired: covered by `TapTest`.

**Flavors**

3. `[both]` Install the other flavor over the top.

**Web app**

4. `[browser]` Sign in: Inventory shows the stock.
"""

DATA = """\
changes = ["android/", "web/", "server/", "deploy/", "Dockerfile"]
always = [1]
# The record lists the steps in this order.
run_order = [1, 2, 3, 4, 5]

[shared_web]
web = ["lib/api/client.ts"]
files = ["web/package.json"]

[trigger_nothing]
files = ["web/**/*.md", "web/**/*.test.ts", "server/tests/"]
parts = [{ file = "android/app/build.gradle", match = '^androidComponents\\s*\\{' }]

[[full_run]]
name = "a major or minor version"
kind = "version"

[[full_run]]
name = "a change to the permissions in an AndroidManifest.xml"
kind = "lines"
files = ["android/app/src/*/AndroidManifest.xml"]
match = "<uses-permission"

[[full_run]]
name = "a change to the image's base, other than a digest update"
kind = "lines"
files = ["Dockerfile"]
match = '^FROM\\s+python:'
ignore = '@sha256:[0-9a-f]+'

[[full_run]]
name = "a changed release key"
kind = "manual"

[[full_run]]
name = "a migration that restoring a backup can't undo"
kind = "manual"
files = ["server/src/rollcall/migrations/"]

[[sections]]
name = "Setup"
kotlin = ["MainActivity", "main/AndroidManifest.xml"]
web = ["routes/pair/"]

[sections.steps]
1 = "either"
5 = { flavor = "either", kotlin = ["SecureStore"] }

[[sections]]
name = "Scanning"
kotlin = ["Tag*"]
web = ["lib/phone/scan-flow.ts"]

[sections.steps]
2 = "either"

[[sections]]
name = "Flavors"
parts = [{ file = "android/app/build.gradle", match = '^\\s*productFlavors\\s*\\{' }]

[sections.steps]
3 = "both"

[[sections]]
name = "Web app"
shared_web = true
web = ["**"]
except = { web = ["lib/phone/", "routes/pair/"] }
files = ["server/src/rollcall/webapp.py"]

[sections.steps]
4 = "browser"
"""

GRADLE = """\
apply plugin: 'com.android.application'

android {
    versionCode 1
    productFlavors {
        google {
            dimension "distribution"
        }
    }
}

androidComponents {
    onVariants(selector().all()) { variant ->
        println variant.name
    }
}
"""

DOCKERFILE = """\
FROM node:24@sha256:aaaa AS web
FROM python:3.12-slim@sha256:1111 AS server
"""

MANIFEST = """\
<manifest>
    <uses-permission android:name="android.permission.INTERNET" />
</manifest>
"""


@pytest.fixture
def repo(tmp_path: Path) -> ScopeRepo:
    """A repository whose `v1.0.0` holds the small checklist and some app, web and server files."""
    repo = ScopeRepo(tmp_path)
    repo.write("docs/checklist.md", CHECKLIST)
    repo.write("docs/checklist.toml", DATA)
    repo.write("android/app/build.gradle", GRADLE)
    repo.write("android/app/src/main/AndroidManifest.xml", MANIFEST)
    repo.write("Dockerfile", DOCKERFILE)
    repo.write("web/README.md", "# Web\n")
    repo.tag("v1.0.0")
    return repo
