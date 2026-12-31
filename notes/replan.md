# Proposed changes to #448-#466 after the spike (needs the owner's yes)

Rule for every slice: Python code that other Python still calls stays until its last caller moves; the routes go with their slice.
New "blocked by" (only changed ones):
- #452 += #463 (tag decoder). Also ports holds + the stock-change reaction (filament_retry, pipeline moves) in the same transaction.
- #458 += #459. Also the stale-push sweep.
- #453: #452, #458, #459. Also the catalog sync schedule (shares the syncer with Refresh now); suggestions notify.
- #454: #453 (shopping stage, similar colours), #458, #459 (notifications).
- #459: all settings groups except home-assistant.
- #461: #457, #458, #459. Also the database poll with low-stock, nearly-out and almost-gone notifications, and the home-assistant settings group.
- #462 += #455 (rc-admin re-reads 3MF files).
- #464: only nightly backups and backup-failed emails (#459, #462).
- #465 += #458, #459. Also printers routes and /printers/current-jobs, /printers/status (live state in memory).
- #460 += #465 (printer status tool).
- NEW: web app files, /docs + OpenAPI, body limits for unknown paths. Blocked by #448, blocks #466.
- #466 += new ticket; also cargo-mutants (user story 32).
