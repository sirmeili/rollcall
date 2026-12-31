# Release checklist

Run on each release candidate: the phone steps on the release-signed APK installed from it, on a test phone paired with the test server, and the browser steps in a desktop browser on the test server, once it runs the candidate. [docs/releasing.md](releasing.md#checklist) says how a release is scoped and run, and where the results go: the release's record issue.

- **Step ids.** A step's number is its id, and it never changes: a new step is added at the end, and a removed step stays as `Retired.`, so a `Result:` line and a reference such as "as in 3" keep meaning the same step.
- **Flavors.** Each step names the flavor it needs: `[either]` runs once, on either flavor; `[both]` runs on `google` and on `foss`; `[google]` and `[foss]` run on that flavor only. `[browser]` runs once, in a desktop browser.
- **Step 48's flavor.** Step 48, the Obtainium update, is `[either]`, but the scope script picks its flavor, one per release, alternating: the flavor it didn't run on in the previous release's record, or `google` when it finds no record. It runs on both flavors on a full run, or when a flavor's own code changes: the `google` or `foss` source set, `Flavor` or `AppFlavor` ([docs/releasing.md](releasing.md#checklist)).
- **The server** in every step is the test server ([GLOSSARY.md](../GLOSSARY.md), Test server), never the live one: its address, stopping and starting it, and pairing with it all mean the test server. It is restored on the previous release and upgraded to the candidate before the checklist starts ([docs/releasing.md](releasing.md)).
- **Scope as data.** Which steps a release candidate runs is kept in [checklist.toml](checklist.toml): the Always and every-candidate lists, each section's steps with their flavor marks and triggers, the shared web code, the files that trigger nothing, the full-run triggers and the run order. This page holds the steps' text and the rules below, not the triggers. `uv run scripts/checklist_scope.py <previous release's tag> <candidate's tag>` prints a release candidate's scope from them ([docs/releasing.md](releasing.md#checklist)).
- **Run order.** The record lists the steps in scope in the run order in [checklist.toml](checklist.toml), not by id: grouped by what has to be set up, so one setup serves many steps, and 65, which empties the test server, is last. [Run order](#run-order) lists the groups, with what each needs. A new step keeps the next free id and goes in the data file's run order and in that table, in the group whose setup it needs.
- **Always** steps run on every release candidate, whatever changed.
- **Every-candidate** steps rerun on rc.2 and later, whatever changed since the previous candidate, because they check the new APK and image themselves. Every other step's pass carries from the previous candidate unless those changes trigger it ([GLOSSARY.md](../GLOSSARY.md), Carried result).
- **Triggers.** Each section names the app's Kotlin code, the web app's code and the server's files that trigger it. A class's name covers its file in any source set (`main`, `google`, `foss`). A changed file runs every section that names it. The shared web code, such as the API client, the shared components and the web app's dependencies, runs every section that uses it. A step with triggers of its own runs only on a full run or when one of them fires.
- **Dev-only dependency changes trigger nothing**: a `web/package-lock.json` change touching only packages marked `"dev": true`, a `web/package.json` change touching only `devDependencies`, or a `server/uv.lock` change touching only packages outside what the server's runtime dependencies pull in. A package used by both runtime and dev code counts as runtime. The packages the web app and the phone app ship are in `web/package.json`'s `dependencies`, so a bump to one is a runtime change. A full-run trigger in one of them, such as a Capacitor upgrade, still fires.
- **Unmapped files.** A changed file in `android/`, `web/`, `server/`, `server-rs/` or `deploy/`, or `Dockerfile` or `.dockerignore`, that no section names (or a changed part of `android/app/build.gradle` that none names) makes the release a full run, and the record lists it, so its section can be named in the data file. Such a file is now caught in the pull request that changes it: CI fails it there (`scripts/checklist_scope.py --check`), so it is named in the data file before a release finds it. Test files trigger nothing, nor do docs and the checks in `android/scripts/` and `web/scripts/`, which aren't built into the app.
- **Full run**, the whole checklist, when a full-run trigger fires, such as a major or minor version. The script finds each one it can in the changes, and lists the two it can't, a changed release key and a migration that restoring a backup can't undo, to check by hand.

## Run order

For a full run on one phone. A smaller scope runs the steps it has in the same order, and skips a setup no step needs.

Have ready before starting:

- **Accounts** on the test server: an Admin; an Editor who is also a Requester; and a Viewer who isn't a Requester.
- **Print requests**: one Submitted, for 36 and 41, and about ten of the Editor's own that can be marked Done.
- **On the PC**: a photo to add on Done, `adb`, and the Cloudflare Access service token's client ID, to put back after 23.
- **On the phone**: Obtainium, ntfy, a 3MF, a model of 80 to 95 MB, a photo, the file 83 names and the Firebase key file.
- **To scan**: a spool the server knows, one it has never seen, one sealed in its box, and a card that isn't a Bambu tag.
- **The candidate's `google` and `foss` APKs**: one phone runs both, one after the other.

| Group | Steps | The phone and the server |
| --- | --- | --- |
| A | 62, 70, 64, 48 | The PC's browser; then the phone, still on the previous release, updated by 48. On a full run 48 needs the previous release of `foss` too. |
| B | 82, 29 | `google`, not set up: unlink it first. 82 ends in C. 29 is away from home. |
| C | 3, 5, 24, 2, 6, 9, 7, 10, 11, 12, 13, 37, 38, 72 | At home, paired with a code by 3 over the `https://` hostname. Start `adb logcat` before 3, for 24. |
| D | 14, 8, 15, 71, 16 | The same pairing, with the server stopped before 14 and started in 16. |
| E | 81, 46, 36, 40, 41, 19, 68 | The same pairing, signing in to the full app: 81 as the Editor, then the Viewer; 46 to 41 as the Admin. 19 revokes the phone, and 68 pairs it again over plain HTTP. |
| F | 28, 30 | Unlinked, then set up by signing in as the Viewer. Start the server again after 28. |
| G | 25, 47, 27, 73, 74, 75, 76, 77, 78, 79, 80, 83, 45, 51, 43, 44, 22, 50 | RollCall's storage cleared, then set up by signing in as the Editor, with ntfy. At home up to the first half of 51, then away; 22 ends at home, and 50 is away again. |
| H | 52, 55, 53, 23 | ntfy uninstalled and RollCall's storage cleared, then set up by signing in as the Editor. Start `adb logcat` before signing in, for 52. 53 installs ntfy again. After 23, put the client ID back. |
| I | 56, 54, 49 | `google` uninstalled and `foss` installed: paired with a code for 56, then unlinked and set up by signing in as the Editor for 54. 49 uninstalls ntfy. |
| J | 65 | The PC's browser. It empties the test server. |

## Steps

**Setup and pairing**

1. Retired: covered by `SetupAndPairingTest.step01_firstLaunchOpensSetUpThisPhone`.
2. `[either]` With NFC turned off in Android settings, Scan says NFC is off. Turn NFC on and come back: within a few seconds it asks for a tap, without restarting the app.
3. `[either]` Pair with a code instead: on the PC, register a device on Devices, set the test server's address and show the QR code. Scan it in the app: the app opens Scan, and within a minute Devices shows the phone Online with the release candidate's version, such as `app-1.3.0-rc.1`, and Account shows **RollCall app 1.3.0-rc.1**.
4. Retired: covered by `SetupAndPairingTest.step04_typedPairingRefusesAnAddressOffTheLan` and `SetupAndPairingTest.step04_theServerAddressStepRefusesAnAddressOffTheLanButNotTheStack`.

<!-- A new list, so Markdown keeps the step ids that follow: a step added later takes the next free number. -->

66. Retired: covered by `EncryptedStorageTest.step66_theSecureStoreHoldsOnlyHexValues`, on the debug APK built from the candidate's commit.
67. Retired: covered by `SetupAndPairingTest.step67_theAppOptsOutOfBackup`.
68. `[either]` Plain HTTP ([ADR-0011](adr/0011-android-plain-http-lan-check-at-pairing.md)): at home, pair over the test server's plain LAN address (`http://<server>:8001`, not the tunnel) and record a scan: Activity shows it.

**Scanning**

5. `[either]` Tap a spool the server knows: once the whole tag is read the phone buzzes once and beeps (the beep follows the notification volume); the card then shows its name, color swatch and state with its date, and the suggested action is highlighted.
6. `[either]` Choose an action: the app shows "Recorded …", and Activity shows the event from the phone.
7. `[either]` Tap and choose nothing: after 15 seconds the screen goes back to waiting, and no event is recorded.
8. `[either]` A known spool never offers the same action twice, so this one is checked offline (see 14).
9. `[either]` Undo on the last scan: the app shows "Undid …", and Activity shows the event undone.
10. `[either]` Tap a spool the server has never seen: New is offered, and choosing it adds the spool.
11. `[either]` Tap a card that is not a Bambu tag, such as a transit card: nothing breaks, and the app keeps waiting for a tap.
12. `[either]` Pull a spool away during the read: two short buzzes and a low tone, and the app keeps waiting for the next tap. Leave a spool on the phone after a read: it is not read again until it is lifted and tapped again.
13. `[either]` A sealed spool reads through its box, as in M0a.

**Offline**

14. `[either]` Stop the server, then tap a spool: the card shows the product decoded on the phone with New, Opened and Empty. Choose one: Scan shows "1 queued". Tap the same spool within 30 seconds and choose the same action: the app says it was already recorded, and the queue still holds one scan (check 8).
15. `[either]` Undo the queued scan: the queue is empty, and nothing reaches the server later.
16. `[either]` Queue another scan, then start the server: within a few minutes the queue empties, and the spool's History shows the event with the time of the tap. Activity shows the time the server recorded it instead.
17. Retired: covered by `OfflineTest.step17_reopeningTheAppKeepsItPairedAndOnScan`, and by 71.

<!-- A new list, so Markdown keeps the step ids that follow: a step added later takes the next free number. -->

71. `[either]` A queued scan survives closing the app, the part of the retired 17 that needs a tag: with the server still stopped after 15, queue a scan as in 14, then close the app fully and reopen it: Scan still shows "1 queued".

**Full web app and unpairing**

18. Retired: covered by `FullAppAndUnpairingTest.step18_theFullAppSignsInItsPagesWorkAndScanReturnsToScan`.
19. `[either]` Revoke the phone's token on Devices: the next scan says to pair the phone again.
20. Retired: covered by `FullAppAndUnpairingTest.step20_unlinkRevokesTheTokenAndReturnsToPairing`.
21. Retired: covered by `FullAppAndUnpairingTest.step21_unlinkWithTheServerStoppedKeepsThePhoneListed`.
22. `[either]` Away from home (mobile data, with the Access service token saved in Settings and the app opened once at home): the pages load without an Access sign-in, Scan shows Away, and a scan is decoded on the phone and queued. Back home, the queue empties and Activity shows the scan.
23. `[either]` Without the service token, away from home: on the Settings page, under Scanners, empty the Cloudflare Access client ID and save, then clear RollCall's storage in Android's settings, set the phone up again at home and sign out. Emptying the ID alone isn't enough: a phone that was away with the token before can still show Away. Then turn Wi-Fi off: Scan shows Offline (not Online), a queued scan stays queued, and sign-in says it cannot reach the server instead of waiting.
24. `[either]` With the phone on USB, `adb logcat` captured during pairing and a scan shows no device token, tag key constant, tag UID or block data. Search it for `rcd_`, `ftd_` and for the UID's hex digits.

**Setting up by signing in**

25. `[either]` Unlink, then at home enter the test server's address and sign in as an Editor: the app sets itself up without a code and asks what the phone is mainly for. Devices lists the phone under its model name, belonging to that user.
26. Retired: covered by `SettingUpBySigningInTest.step26_lookingAtStockOpensOnInventoryAndScanningOnScan`.
27. `[either]` Scan a spool and record an action: Activity shows it as "user (phone model)".
28. `[either]` Set up a phone as a Viewer: tapping a spool shows its card with Info and Cancel only and "Your account can look spools up but not record them". With the server stopped, the card has Cancel only, and the message says first that the server can't be reached.
29. `[either]` Try setting up away from home (mobile data): the app says to finish setting up at home. "Use a different server" goes back to the address.
30. `[either]` Unlink a phone set up by signing in: it is signed out and back at the address step.

<!-- A new list, so Markdown keeps the step ids that follow: a step added later takes the next free number. -->

69. Retired: covered by `StartScreenTest.step69_theStartScreenOnTheDarkThemeMatchesItsReference`.

**Back button**

Run each step with the swipe-back gesture and, where the phone has one, the Back key.

31. Retired: covered by `BackButtonTest.step31_backReturnsToTheSpoolThenToInventory`.
32. Retired: covered by `BackButtonTest.step32_backOnTheOpeningScreenSendsTheAppToTheBackgroundKeepingScan`, and by 72.
33. Retired: covered by `BackButtonTest.step33_backOnTheStartScreenDoesNothing`.
34. Retired: covered by `BackButtonTest.step34_backClosesTheMenuFirst`.
35. Retired: covered by `BackButtonTest.step35_backClosesTheSpoolsFilterSheetLeavingTheFilters` and `BackButtonTest.step35_backClosesTheCatalogFilterSheetLeavingTheFilters`.
36. `[either]` A dialog closes first: as an Admin, open a submitted print request, tap Reject, then press Back. The dialog closes, the request stays Submitted, and Back again leaves the page.
37. `[either]` A scan card before choosing an action: on Scan tap a spool, then press Back. The card closes, Scan is back at Ready, and nothing is recorded: Activity has no new event. Do the same with Delivery on: Delivery stays on and its list is unchanged.
38. `[either]` A scan card after choosing an action: on Scan tap a spool and choose an action, then press Back. The card closes and Scan is back at Ready, with the action kept, not undone: Activity shows it. Do the same with Delivery on: Delivery stays on and the spool stays in its list.
39. Retired: covered by `BackButtonTest.step39_backAfterTypedPairingSendsTheAppToTheBackground` and `BackButtonTest.step39_backAfterSettingUpBySigningInReturnsToPairingWhichLeadsBackToTheApp`.
40. `[either]` After saving a form (a new print request, an edited request, a new spool), Back from the page it opens skips the form.
41. `[either]` The leave warning: start a new print request and type a title, then press Back. "Leave without saving?" shows: Back on it, or Stay, keeps the form with the title. Press Back again and choose Leave: the previous page shows. Open a submitted request as an Admin, tap Reject, type a reason and press Back: the warning shows, Stay keeps the dialog and the reason, and Leave closes it.

<!-- A new list, so Markdown keeps the step ids that follow: a step added later takes the next free number. -->

72. `[either]` Delivery to the background, the part of the retired 32 that needs a tag: close the app fully and reopen it, so Scan has nothing before it. Turn on Delivery and record a spool, then press Back: the app goes to the background without closing. Reopen it from the recent apps: Scan shows, with Delivery on and the spool in its list.

**Flavors**

The emulator tests swap the flavors (42) on every release candidate, whatever changed, so this section's triggers, the flavors' own code, name no step to run by hand. They stay in [checklist.toml](checklist.toml), so a change to a flavor's code is mapped, not an unmapped file, and 48 runs on both flavors when one fires.

42. Retired: covered by `FlavorsTest.step42_theOtherFlavorInstallsOverTheTopAndBackStillSetUp`, starting from each flavor. The emulator has no NFC, so it doesn't record a scan: the every-candidate steps 5 and 6 scan on the installed flavor, and 48 on both flavors when a flavor's own code changes.

**Phone notifications**

43. `[either]` On a phone set up by signing in, with ntfy installed and RollCall's notifications allowed in Android's settings, close the app and turn Wi-Fi off (mobile data). From a PC, mark one of that user's print requests Done: the notification shows within a minute, and Android's settings for RollCall list a channel for each kind.
44. `[either]` Tap it: the app opens on the request's page. From the PC, add a photo to that request. Still on mobile data, with Cloudflare Access in front of the server, open the request again in the app: the photo shows under Photos, and tapping it enlarges it inside the app.
45. `[either]` From a PC, mark another of that user's print requests Done, and leave its notification unopened. Sign out in the full app: the notification still shows, and marking a third request Done from a PC shows no new one within a minute. Tap the one still showing: the app asks to sign in. Sign in again as the same user: the app opens its page, ntfy lists a RollCall subscription again, and the next request marked Done from a PC shows its notification.
46. `[either]` On a shared phone (paired with a code) with ntfy installed, sign in to the full app: ntfy lists no RollCall subscription, and no notifications arrive.
47. `[either]` On an Android 13 or later phone, clear RollCall's storage if it has asked before, then set it up by signing in: Android asks once whether RollCall may show notifications. Refuse: Pairing says RollCall isn't allowed to show notifications and how to allow it, and Account's Phone switches are unchanged. Allow notifications in Android's settings and come back: Pairing says they work, via ntfy. Close and reopen the app: it doesn't ask again.
48. `[either]` On a test phone with the previous release of the same flavor, set up by signing in to the test server while it still ran the previous release, install this release candidate from Obtainium once the test server is upgraded to it ([docs/releasing.md](releasing.md#testing-a-release-candidate)): it installs as an update, without uninstalling, and opens still set up with the test server, on the page chosen in 26, and a scan records. On the first open (at home), Android asks once whether RollCall may show notifications when the previous release had no phone notifications (1.2.0 and older), and doesn't ask when it had; reopening never asks again.
49. `[either]` On Pairing, tap Send a test notification: "Sent a test notification to this phone" shows, and the notification arrives. Uninstall ntfy and open Pairing: it says to install ntfy.
50. `[either]` Away from home (mobile data), unlink the phone: ntfy no longer lists a RollCall subscription, and marking one of that user's print requests Done from a PC shows no notification on it.
51. `[either]` On Wi-Fi at home, with the app closed, mark one of that user's print requests Done with a photo from a PC: the notification shows the photo, and expanding it shows it large. Do it again away from home (mobile data), with Cloudflare Access in front of the server: the photo shows too.
52. `[google]` `google` via FCM: set up Firebase on the Settings page, choosing the downloaded service-account key file in the full app on a phone (a desktop browser's is covered by `web/e2e/admin.spec.ts`): the field shows the file's name and the service account's email, and Save says Saved. On a `google` phone without ntfy (or any other distributor), sign in: Pairing says phone notifications work via Google. On a fresh install, or with RollCall's storage cleared, Firebase starts at once, with no restart. Tap Send a test notification: it arrives. Close the app, turn Wi-Fi off and mark one of the user's requests Done with a photo from a PC: the notification shows with the photo, and tapping it opens the request. With the phone on USB, `adb logcat` captured from sign-in to here shows no FCM token: search it for `APA91`.
53. `[google]` `google` with ntfy installed uses ntfy: install ntfy on the phone from 52 and open RollCall: ntfy lists a RollCall subscription, Pairing says via ntfy, and the next notification arrives through ntfy.
54. `[foss]` `foss` via ntfy: on a `foss` phone with ntfy, steps 43 and 44 pass, and Firebase set up on the server changes nothing (no restart).
55. `[google]` Change a Firebase setting on the Settings page (or pair the `google` phone with another server): the next time the app opens signed in it restarts itself once, a brief flicker about a second after it opens, and FCM notifications still arrive.
56. `[foss]` `foss` QR code: on a `foss` phone, Pair with a code instead and scan the Devices page's QR code: the app asks for the camera the first time, the ZXing scanner reads the code held upright, and pairing finishes as in 3. Back out of the scanner: the app returns to Pairing with nothing scanned.

A phone without MIFARE Classic support should say so on Scan. A Pixel cannot show this, so it is covered by the web tests only.

**Sharing**

73. `[either]` On a phone set up by signing in as a Requester, with the app closed, open a MakerWorld or Printables model page in the browser and share it: RollCall is in the share sheet. Pick it: the app asks Print request or Filament. Tap Print request: New request opens with the page's address in Link, the title empty, and the whole shared text above the form. Fill it in and submit: the request opens.
74. `[either]` In the Photos or Files app, select two items and tap Share: RollCall is not in the share sheet.
75. `[either]` With the app open on another page, such as a request, share a page from the browser again: the app comes to the front with Print request or Filament in place of that page.
76. `[either]` Share a page again and press Back on Print request or Filament: the app shows its opening screen. Share once more, tap Print request, and press Back on New request: the opening screen again, and the shared address is gone from a New request opened by hand.
77. `[either]` Open a Bambu Lab store page for a filament in the browser, share it to RollCall and tap Filament: the shopping list opens with Add to shopping list open (Suggest for a Viewer), nothing picked, and the whole shared text above it. Pick a product or catalog color and tap Add (or Suggest): it is on the shopping list. Share the page again, tap Filament and press Back: the app shows its opening screen.
78. `[either]` In a file manager that labels 3MF files `application/octet-stream`, such as Files by Google, share a 3MF model: RollCall is in the share sheet. Pick it: New request opens straight away, with no Print request or Filament, the file uploading in the model file field and its name above the form. When it has uploaded, fill the form in and submit: the request opens with the file.
79. `[either]` Share a photo from the Photos app to RollCall: New request opens with the photo's name above the form and "… isn't a 3MF or STL file. Choose a .3mf or .stl file." under the model file field, and nothing uploads. Press Back: the opening screen.
80. `[either]` Share a 3MF or STL of 80 to 95 MB from a file manager: New request opens with it uploading, its progress climbing, and it uploads. Then on Android's Settings, Apps, RollCall, Storage and cache, the cache is not grown by the model's size. Open New request by hand and tap Choose file: Android's document picker opens. Pick a model of 80 to 95 MB: it uploads with its progress shown. Choose it again with Replace, and turn Wi-Fi off partway through the upload: within a minute the field says "Upload failed at …%". Turn Wi-Fi back on and tap Try again: it uploads.
81. `[either]` On a phone paired with a code (a shared phone), with no one signed in, share a MakerWorld or Printables page from the browser to RollCall: the sign-in page opens. Sign in as a Requester: the app asks Print request or Filament. Sign out, share the page again and sign in as a Viewer who isn't a Requester: Add to shopping list opens as Suggest, with the whole shared text above it.
82. `[either]` Unlink the phone on Pairing, so it isn't set up, and share a page from the browser to RollCall: the app says "Set up RollCall first" and opens no form. Tap OK: Pairing opens. Once the phone is set up again (3), the app shows its opening screen, not the share.
83. `[either]` With the phone on USB, share RollCall a file it refuses (a `file:` address): `adb shell am start -a android.intent.action.SEND -t application/octet-stream --eu android.intent.extra.STREAM file:///sdcard/Download/dragon.3mf -n io.github.sirmeili.rollcall/.MainActivity`. The app says "RollCall couldn't read that file" and opens no form; tap OK: the opening screen. Run it again with `--es android.intent.extra.TEXT https://makerworld.com/en/models/1` added: the app asks Print request or Filament, and Print request opens New request with that address in Link.

**Web app**

Every step here is now a release spec, run against the release candidate's image in the Release workflow ([web/README.md](../web/README.md)), so none is run by hand.

57. Retired: covered by `step 57` in [web/e2e/release/web-app.release.ts](../web/e2e/release/web-app.release.ts).
58. Retired: covered by `step 58` in [web/e2e/release/web-app.release.ts](../web/e2e/release/web-app.release.ts).
59. Retired: covered by `step 59` in [web/e2e/release/web-app.release.ts](../web/e2e/release/web-app.release.ts).
60. Retired: covered by `step 60` in [web/e2e/release/web-app.release.ts](../web/e2e/release/web-app.release.ts).
61. Retired: covered by `step 61` in [web/e2e/release/web-app.release.ts](../web/e2e/release/web-app.release.ts).

**Server**

The test server has email, Home Assistant and printers off, so it can't check them. A change to the Home Assistant link (`server-rs/src/home_assistant/`) or the printer link (`server/src/rollcall/printer/`) also runs that link's own checklist in [server/README.md](../server/README.md), as [docs/testing.md](testing.md#manual-checklists) says; email is covered by the server's tests.

62. `[browser]` The test server, restored on the previous release and upgraded to this release candidate, answers `/api/v1/health` with the candidate's version, such as `"version": "1.4.0-rc.1"`. Signed in, Account shows **RollCall server 1.4.0-rc.1**, and the restored spools, print requests and users are there: Spools, Requests and Users list what the live server does.
63. Retired: covered by `step 63` in [web/e2e/release/server.release.ts](../web/e2e/release/server.release.ts), and by 70.
64. `[either]` Before 48 updates the test phone, with the test server already on this release candidate: Account shows **RollCall app** with the previous release's version and **RollCall server** with the candidate's, with "This app is on an older release than the server. Update the app." when the previous release shows the server's version at all (1.4.0 and later). After 48, Account shows the candidate's version for both, and no note.
65. `[browser]` Fresh install, run last because it empties the test server, and only on a full run or when its own triggers fire, first-start setup or a migration: stop the test server's stack, remove its data volume (`rollcall-candidate_data`), and update the stack with `RESTORE=0` and the candidate as `ROLLCALL_TAG` and `CANDIDATE_TAG`. At its address, **Set up RollCall** asks for the setup code from the server's log; finish setup with a new Admin account: Inventory opens, empty, and Account shows the candidate's version. The next release candidate starts from a fresh restore, so nothing needs putting back.

<!-- A new list, so Markdown keeps the step ids that follow: a step added later takes the next free number. -->

70. `[browser]` The restored copy reaches nobody, the part of the retired 63 that only the restored live data can show: Settings shows Firebase still set up, and Devices shows each of the live server's phones and scanners revoked or not at all.
