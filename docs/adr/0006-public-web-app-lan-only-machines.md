# The web app may be public; machine access stays on the LAN

People may reach the web app from the internet, but only behind an HTTPS reverse proxy. Scanner routes, bearer tokens (device and machine tokens) and the API docs are answered only from `TRUSTED_NETWORKS`; a bearer token from elsewhere gets 403. This replaced the original "LAN only, never exposed" rule: the whole web app is reachable from the internet, and only scanning and machine access stay on the LAN.

## Consequences

A phone away from home can browse through Cloudflare Access but queues its scans until it is back on the LAN.

## Amended for a user's phone away from home (#471, 2026-12-12)

Through the user's signed-in session, a user's own phone may report its app version from outside the home network (`POST /devices/mine/{device_id}/seen`) and learn from the answer that it is a user's phone away from home, so it can register for phone notifications. Device tokens, the tag key constant, the Access token and scanning stay LAN-only, and reporting in never marks the phone online. Letting the heartbeat's device token through from outside the home network was rejected: it would weaken the rule for every scanner.
