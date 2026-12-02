# Home Assistant is fed by reading the database every 5 seconds

Entities come from a 5-second snapshot of the database, published only when changed, and events from reading new rows on the same cycle, instead of hooks on each write path. This covers every way stock changes (scanners, the web app, the AMS, undo) without touching each one. Only events recorded after the server starts are fired, so a restart never replays history into automations.

The poll always runs, whether or not Home Assistant is set up: it also notices low stock and nearly-out spools for notifications (#217).

## Amended for Nearly out and Almost gone (#317, 2026-12-01)

The poll now writes as well as reads. When it reports a spool as nearly out or almost gone, it saves on the spool when that level last notified about it, and commits that before handing the changes to the listeners. The saved time keeps that level quiet about the spool for 24 hours, through restarts and through the spool being unloaded and loaded again.

Saving first means each notification is sent at most once. If a listener fails, for example because email can't be sent, that notification is lost and the level stays quiet for the 24 hours. Pushes the push sender has accepted still get its own retries. We chose this over saving only after a successful send, which would need each listener to report back which spools it told, across several people and channels. A send that reached some of them would then tell all of them again at the next crossing, and repeated notifications are what #317 fixed.
