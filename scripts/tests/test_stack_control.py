"""The stack control (android/scripts/stack-control.py), which lets the emulator tests stop and
start the end-to-end stack's server: run as on the host, with a fake `docker` on its PATH and a
fake server health check."""

import http.client
import json
import os
import socket
import subprocess
import sys
import threading
import time
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[2] / "android/scripts/stack-control.py"
COMPOSE = "deploy/test/compose.yaml"
CONTAINER = "0123456789ab"

FAKE_DOCKER = """\
import json, os, sys
with open(os.environ["FAKE_DOCKER_LOG"], "a") as log:
    log.write(json.dumps(sys.argv[1:]) + "\\n")
if os.environ["FAKE_DOCKER_EXIT"] != "0":
    sys.stderr.write("docker: no daemon\\n")
    sys.exit(int(os.environ["FAKE_DOCKER_EXIT"]))
if sys.argv[1] == "compose":
    print(os.environ["FAKE_DOCKER_CONTAINER"])
"""


class Health(BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        self.send_response(200 if self.path == "/api/v1/health" else 404)
        self.end_headers()

    def log_message(self, *args: object) -> None:
        pass


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Control:
    """The stack control, running, and what it asked docker to do."""

    def __init__(self, root: Path, docker_exit: int, container: str) -> None:
        bin_dir = root / "bin"
        bin_dir.mkdir()
        docker = bin_dir / "docker"
        docker.write_text(f"#!{sys.executable}\n{FAKE_DOCKER}")
        docker.chmod(0o755)
        self.log = root / "docker.log"
        self.health = HTTPServer(("127.0.0.1", 0), Health)
        threading.Thread(target=self.health.serve_forever, daemon=True).start()
        self.port = free_port()
        env = {
            **os.environ,
            "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}",
            "FAKE_DOCKER_LOG": str(self.log),
            "FAKE_DOCKER_EXIT": str(docker_exit),
            "FAKE_DOCKER_CONTAINER": container,
            "TEST_PORT": str(self.health.server_address[1]),
        }
        self.process = subprocess.Popen(
            [sys.executable, str(SCRIPT), COMPOSE, str(self.port)],
            env=env,
            stderr=subprocess.DEVNULL,
        )
        self._wait_until_listening()

    def _wait_until_listening(self) -> None:
        deadline = time.monotonic() + 10
        while True:
            try:
                socket.create_connection(("127.0.0.1", self.port), timeout=1).close()
                return
            except OSError:
                if time.monotonic() > deadline:
                    raise
                time.sleep(0.05)

    def post(self, path: str) -> tuple[int, str]:
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        try:
            connection.request("POST", path)
            response = connection.getresponse()
            return response.status, response.reason
        finally:
            connection.close()

    def docker_calls(self) -> list[list[str]]:
        if not self.log.exists():
            return []
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def close(self) -> None:
        self.process.terminate()
        self.process.wait(timeout=10)
        self.health.shutdown()
        self.health.server_close()


@pytest.fixture
def control(tmp_path: Path, request: pytest.FixtureRequest) -> Iterator[Control]:
    docker_exit, container = getattr(request, "param", (0, CONTAINER))
    running = Control(tmp_path, docker_exit, container)
    yield running
    running.close()


FIND = ["compose", "-f", COMPOSE, "ps", "--all", "-q", "rollcall"]


def test_stop_stops_the_server_s_container(control: Control) -> None:
    status, _ = control.post("/server/stop")

    assert status == 204
    assert control.docker_calls() == [FIND, ["stop", CONTAINER]]


def test_start_starts_the_server_s_container_and_answers_once_the_server_does(
    control: Control,
) -> None:
    status, _ = control.post("/server/start")

    assert status == 204
    assert control.docker_calls() == [FIND, ["start", CONTAINER]]


def test_any_other_request_is_not_found_and_runs_nothing(control: Control) -> None:
    status, _ = control.post("/server/restart")

    assert status == 404
    assert control.docker_calls() == []


@pytest.mark.parametrize("control", [(1, CONTAINER)], indirect=True)
def test_a_docker_failure_is_a_server_error(control: Control) -> None:
    status, _ = control.post("/server/stop")

    assert status == 500
    assert control.docker_calls() == [FIND]


@pytest.mark.parametrize("control", [(0, "")], indirect=True)
def test_a_stack_without_its_server_container_is_a_server_error(control: Control) -> None:
    status, reason = control.post("/server/start")

    assert status == 500
    assert reason == "the stack's server container isn't there: is the stack up?"
    assert control.docker_calls() == [FIND]
