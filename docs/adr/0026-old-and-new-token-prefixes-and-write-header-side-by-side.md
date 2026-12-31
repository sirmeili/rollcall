# Old and new token prefixes and write header values are accepted side by side

Renaming the code to RollCall (#72) changes three values that clients already running hold or send: device tokens started `ftd_`, machine tokens `ftm_`, and the web app sent `X-Requested-With: filament-tracker` on every write. Phones now update in place through releases (Obtainium), and the server is updated by hand, so for a while a phone on the old release talks to the new server, and every paired phone, handheld scanner and Home Assistant holds a token issued under the old name. From the rename, the server issues and rotates device tokens as `rcd_`, makes machine tokens as `rcm_`, and the web app (and so the phone's copy) sends `X-Requested-With: rollcall`. Authentication still accepts `ftd_` device tokens and `ftm_` machine tokens for what they could do before, and the write check accepts `rollcall` and `filament-tracker`; a write with neither is still refused. Stored tokens are not changed, and the phone's pairing check accepts a token starting `rcd_` or `ftd_`. Removing the old values is #298.

## Considered options

- **Switching to the new values only**: every phone and scanner would pair again, Home Assistant would need a new machine token, and a phone updated after the server would fail every save until it was. The rename would no longer be a normal release.
- **Rewriting stored tokens to the new prefix**: impossible, because only a hash of each token is stored, and the clients hold the old text anyway.
- **Keeping the old values for good**: two names for one app forever, which the rename exists to end.

## Consequences

- There are two device token prefixes, two machine token prefixes and two header values in the code until #298 removes the old ones. #298 can land once every phone runs a release that sends `rollcall`; old tokens then stop working, so it also means re-pairing anything still holding an `ftd_` token and making Home Assistant a new `rcm_` token.
- The header is no weaker: a page on another site can add neither value.

## Where the old names are

Every place the rename keeps an old name, which #298 (or a later clean-up) removes:

- `server/src/rollcall/auth.py`: the `ftd_` and `ftm_` token prefixes (`DEVICE_TOKEN_PREFIXES`, `MACHINE_TOKEN_PREFIXES`) and the `filament-tracker` header value (`CSRF_ACCEPTED_VALUES`).
- `server-rs/src/callers/tokens.rs` and `server-rs/src/callers/mod.rs`: the same prefixes and header value, for the routes the Rust front door serves.
- `web/src/lib/pairing.ts`: the `ftd_` prefix the pairing check accepts.
- `server/src/rollcall/ha/entities.py`: the old Home Assistant node and base topic, `filament_tracker` (`OLD_NODES`).
- `server/src/rollcall/services/backup.py`: the `filament-<time>.db` backup names (`NAME`).
- `server-rs/src/old_name.rs`, and `server/src/rollcall/db/old_name.py` for `rc-admin backup`: the move from the old database name, `filament.db`.
- `deploy/candidate/compose.yaml`: the bridge for the first release after the rename, `prepare`'s `DATABASE_URL` and `rm`, and the `candidate` command's choice of `filament_tracker.main`; with it, the matching sentence in `docs/releasing.md` and the `filament.db` assert in `server/tests/deploy/test_upgrade.py`, whose `ft-admin` and `filament-` fallbacks go once the previous release is a RollCall one.
