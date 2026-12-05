# Device checks run on an emulator in the Release workflow, against the signed APKs

Checklist steps that need the app running on Android but no NFC tag, camera, notification distributor, Obtainium or network away from home run as UiAutomator tests on an Android emulator in the **Release** workflow (#284). The emulator is API 36 (the `targetSdk`) with a `google_apis` image. It installs the release-signed APK of each flavor (`google` and `foss`) and pairs it with the candidate's image in the Compose end-to-end stack. A failure blocks the prerelease, like the image's end-to-end and upgrade tests, and nothing retries automatically. Each step these tests take over is retired from the checklist, naming the test that replaced it, and each test names the step id it replaced.

We chose the Release workflow over running the tests on every pull request. Pull request CI would catch a regression sooner, but it would test a debug build, not the signed APKs a test phone installs, and it would add an emulator boot to every Android or web change. The steps these tests replace were only ever checked on a release candidate, so checking them there, on the exact APKs being released, keeps their meaning while taking them off the tester's hands.

We also chose a single API level. Adding the `minSdk` (24) would double the run for a range no test phone covers today.

## Consequences

- A regression these tests catch shows up only when a release candidate is tagged, not at merge, so it costs a new release candidate to fix.
- The Release workflow gets slower by an emulator boot and a run for each flavor.
- Old Android versions stay untested, as before.
- Moving these tests into pull request CI later means building and signing release APKs there, or accepting that they test a debug build.
