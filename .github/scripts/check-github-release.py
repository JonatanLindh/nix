#!/usr/bin/env python3
"""Has a GitHub repo published a release other than the one we pin?

usage: check-github-release.py <owner/repo> <tag>

Exit status follows the ##CHECK: convention (see checks.py):
  0  yes: the latest release has a different tag than <tag>
  1  no: <tag> is still the latest release
  2  unknown: API or network failure, no releases, a tag that doesn't look
     like a tag, bad arguments
Talks to GitHub through `gh api`, so it uses gh's login (GH_TOKEN in CI).
Only the tag name is read, and only printed when it looks like a tag; the
release title and notes never are.
"""

import re
import subprocess
import sys

YES, NO, UNKNOWN = 0, 1, 2
TAG = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+-]{0,63}")


def fail(msg: str) -> "NoReturn":
    print(f"check-github-release: {msg}", file=sys.stderr)
    sys.exit(UNKNOWN)


def main(argv: list[str]) -> None:
    if len(argv) != 2:
        fail(__doc__.split("\n\n")[1])
    repo, pinned = argv
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
        fail(f"repo must be owner/name, got {repo!r}")
    if not TAG.fullmatch(pinned):
        fail(f"tag must look like a tag, got {pinned!r}")

    path = f"repos/{repo}/releases/latest"
    r = subprocess.run(
        ["gh", "api", path, "--jq", ".tag_name"],
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        fail(f"gh api {path}: {r.stderr.strip()}")
    latest = r.stdout.strip()
    if not TAG.fullmatch(latest):
        # Fetched text: keep it off stdout.
        fail(f"latest release tag doesn't look like a tag: {latest!r}")

    if latest == pinned:
        print(f"{repo} {pinned} is still the latest release")
        sys.exit(NO)
    print(f"{repo} has a newer release: {latest} (pinned: {pinned})")
    sys.exit(YES)


if __name__ == "__main__":
    main(sys.argv[1:])
