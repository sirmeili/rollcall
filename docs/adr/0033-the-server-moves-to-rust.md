# The server moves to Rust, one route group at a time

The whole server moves from Python to Rust over the 1.5.0 release cycle (#306). No fault in the Python server drives this. The reasons are:

- **One thread at a time.** The GIL lets one thread run Python at a time, so CPU-heavy work in one request, such as reading a 3MF file or making thumbnails, slows every other request.
- **Safety.** Many mistakes that Python shows only at run time are compile errors in Rust.
- **Size.** The image carries a Python runtime and a virtualenv, and RollCall runs on small hosts at home.
- **Experience.** The owner wants to learn what an AI-led change of language is like on a real, well-tested codebase.

The move follows the strangler pattern. A Rust front door takes every request and forwards it to the Python server. Then route groups and background jobs move one at a time: a group's tests are ported and pass against Python first, then its code moves, then the Python code goes. Clients see no change, and `main` works at every step. ADR-0034 records how the two processes run together meanwhile.

The first tickets are a spike, with go criteria in #306. If one isn't met, the plan is revised before anything else moves.

## Considered options

#306 names these without saying why each was passed over. Measured against the reasons above:

- **Staying on Python**: it works today, but keeps all of the above.
- **PyO3 extensions**, moving only the CPU-heavy parts into Rust modules called from Python: helps with those parts, but keeps the Python runtime in the image and two languages for good.
- **The free-threaded build of Python 3.14**: removes the GIL, but not the other reasons.
- **A rewrite alongside the existing server**, switched over at the end: two copies of the server to maintain until then, and no proof that it behaves the same until the last day.

## Consequences

- 1.4.0 is the last Python release. Partly moved builds ship only as `1.5.0-rc.N`.
- New server features wait until 1.5.0, so nothing is ported twice.
- Until then the repository has two servers' code, in `server/` and `server-rs/`, each with its own commands and CI job.
