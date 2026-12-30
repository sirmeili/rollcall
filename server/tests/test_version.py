"""The release this server says it is, which the MCP endpoint gives. Health has it too, from the
Rust front door, with its own tests (`server-rs/`)."""

import pytest

from rollcall.version import server_version

COMMIT = "0123456789abcdef0123456789abcdef01234567"


@pytest.mark.parametrize(
    ("version", "commit", "expected"),
    [
        ("1.4.0", COMMIT, "1.4.0"),
        (" 1.4.0-rc.1 ", "", "1.4.0-rc.1"),
        ("", COMMIT, "dev (0123456)"),
        ("", "", "dev"),
    ],
)
def test_the_version_is_the_one_the_image_was_built_with(
    version: str, commit: str, expected: str
) -> None:
    environ = {"ROLLCALL_VERSION": version, "ROLLCALL_COMMIT": commit}

    assert server_version(environ) == expected


def test_a_server_not_built_as_an_image_is_a_development_one() -> None:
    assert server_version({}) == "dev"
