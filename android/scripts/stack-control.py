#!/usr/bin/env python3
"""The stack control: lets the emulator tests stop and start the end-to-end stack's server.

The tests run on the emulator, which can't run docker, so run-emulator-tests.sh starts this
on the host while they run. The emulator reaches it at the host's address, 10.0.2.2. It
answers two requests, and nothing else:

    POST /server/stop    stops the server's container
    POST /server/start   starts it again, and answers once the server does

    stack-control.py <compose file> [port, 18001 by default]

It listens on 127.0.0.1 only. TEST_PORT is the server's port on the host, as for the stack.
"""

import os
import subprocess
import sys
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer

COMPOSE_FILE = sys.argv[1]
PORT = int(sys.argv[2]) if len(sys.argv) > 2 else 18001
HEALTH = f"http://127.0.0.1:{os.environ.get('TEST_PORT', '18000')}/api/v1/health"
START_TIMEOUT_S = 120


def docker(*args: str) -> str:
    result = subprocess.run(  # noqa: S603 - fixed arguments
        ["docker", *args],  # noqa: S607 - docker on PATH
        capture_output=True,
        text=True,
        check=True,
    )
    return result.stdout


def container() -> str:
    """The server's container, whichever image the stack was started with."""
    found = docker("compose", "-f", COMPOSE_FILE, "ps", "--all", "-q", "rollcall").strip()
    if not found:
        raise RuntimeError("the stack's server container isn't there: is the stack up?")
    return found


def answers() -> bool:
    try:
        with urllib.request.urlopen(HEALTH, timeout=2) as response:
            return response.status == 200
    except OSError:
        return False


def stop() -> None:
    docker("stop", container())


def start() -> None:
    docker("start", container())
    deadline = time.monotonic() + START_TIMEOUT_S
    while not answers():
        if time.monotonic() > deadline:
            raise RuntimeError(f"the server didn't answer within {START_TIMEOUT_S} s")
        time.sleep(1)


ACTIONS = {"/server/stop": stop, "/server/start": start}


class Control(BaseHTTPRequestHandler):
    def do_POST(self) -> None:
        action = ACTIONS.get(self.path)
        if action is None:
            self.send_error(404)
            return
        try:
            action()
        except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
            self.send_error(500, str(error))
            return
        self.send_response(204)
        self.end_headers()


if __name__ == "__main__":
    HTTPServer(("127.0.0.1", PORT), Control).serve_forever()
