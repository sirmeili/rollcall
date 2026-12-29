"""A throwaway git repository with a small checklist, for running the scope script against."""

import subprocess
import sys
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "checklist_scope.py"


class ScopeRepo:
    def __init__(self, root: Path) -> None:
        self.root = root
        self.git("init", "--quiet", "--initial-branch=main")
        self.git("config", "user.email", "tester@example.com")
        self.git("config", "user.name", "Tester")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "tag.gpgsign", "false")

    def git(self, *args: str) -> str:
        return subprocess.run(
            ["git", *args], cwd=self.root, check=True, capture_output=True, text=True
        ).stdout

    def write(self, path: str, text: str) -> None:
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def remove(self, path: str) -> None:
        self.git("rm", "--quiet", path)

    def tag(self, name: str) -> None:
        self.git("add", "--all")
        self.git("commit", "--quiet", "--allow-empty", "-m", name)
        self.git("tag", name)

    def scope(
        self, previous: str, candidate: str, *args: str, env: dict[str, str] | None = None
    ) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SCRIPT), previous, candidate, *args],
            cwd=self.root,
            capture_output=True,
            text=True,
            env=env,
        )

    def check(self, base: str, head: str, folder: str = ".") -> subprocess.CompletedProcess[str]:
        """Run the check from that folder of the repository."""
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--check", base, head],
            cwd=self.root / folder,
            capture_output=True,
            text=True,
        )


def section(output: str, heading: str) -> list[str]:
    """The lines under `heading:` in the script's output, up to the next blank line."""
    lines = output.splitlines()
    start = lines.index(f"{heading}:") + 1
    end = next((i for i in range(start, len(lines)) if not lines[i]), len(lines))
    return lines[start:end]
