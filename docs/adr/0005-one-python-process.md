# One Python process serves the API and the web app

> Replaced by [ADR-0034](0034-two-processes-behind-a-rust-front-door.md) until 1.5.0: while the server moves to Rust, a Rust front door runs in front of the Python process.

The web app is a SvelteKit single-page app built to static files that FastAPI serves at `/`, instead of server-rendered Jinja2 + HTMX. Production stays one Python process in one image; Node.js is needed only to build and test.
