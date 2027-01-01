# One Python process serves the API and the web app

> The app is one process, as decided here, but since 1.5.0 it is a Rust program ([ADR-0033](0033-the-server-moves-to-rust.md)). While the server moved, there were two ([ADR-0034](0034-two-processes-behind-a-rust-front-door.md)).

The web app is a SvelteKit single-page app built to static files that FastAPI serves at `/`, instead of server-rendered Jinja2 + HTMX. Production stays one Python process in one image; Node.js is needed only to build and test.
