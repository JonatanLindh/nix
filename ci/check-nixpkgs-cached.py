#!/usr/bin/env python3
"""Is a package of the locked nixpkgs in cache.nixos.org?

usage: check-nixpkgs-cached.py <attribute path>
  e.g. check-nixpkgs-cached.py gnustep-base

Evaluates the package's output path in flake.lock's nixpkgs as it is,
without the hosts' overlays (an overridden package is never cached), and
asks cache.nixos.org for its narinfo. Cached means Hydra built it: use
this to drop a workaround for a package that failed to build.

Exit status follows the ##CHECK: convention (see checks.py):
  0  yes, 1 no, 2 unknown (bad argument, eval or network failure)
"""

import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CACHE = "https://cache.nixos.org"
SYSTEM = "x86_64-linux"
YES, NO, UNKNOWN = 0, 1, 2
ATTR_PATH = re.compile(r"[A-Za-z_][A-Za-z0-9_'-]*(\.[A-Za-z_][A-Za-z0-9_'-]*)*")
STORE_PATH = re.compile(r"/nix/store/([0-9a-z]{32})-[^/]+")


def fail(msg: str):
    print(f"check-nixpkgs-cached: {msg}", file=sys.stderr)
    sys.exit(UNKNOWN)


def out_path(attr: str) -> str:
    expr = (
        "(builtins.getFlake (toString ./.)).inputs.nixpkgs"
        f".legacyPackages.{SYSTEM}.{attr}.outPath"
    )
    r = subprocess.run(
        ["nix", "eval", "--raw", "--impure", "--expr", expr],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        fail(f"nix eval {attr}: {r.stderr.strip().splitlines()[-1:]}")
    if not STORE_PATH.fullmatch(r.stdout):
        fail(f"nix eval gave {r.stdout!r}")
    return r.stdout


def cached(path: str) -> bool:
    url = f"{CACHE}/{STORE_PATH.fullmatch(path)[1]}.narinfo"
    try:
        with urllib.request.urlopen(urllib.request.Request(url, method="HEAD"), timeout=20):
            return True
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return False
        fail(f"{url}: HTTP {e.code}")
    except (urllib.error.URLError, TimeoutError) as e:
        fail(f"{url}: {e}")


def main(argv: list[str]) -> None:
    if len(argv) != 1 or not ATTR_PATH.fullmatch(argv[0]):
        fail(__doc__.split("\n\n")[1])
    attr = argv[0]
    path = out_path(attr)
    if cached(path):
        print(f"cache.nixos.org has the locked nixpkgs' {attr} ({path})")
        sys.exit(YES)
    print(f"cache.nixos.org lacks the locked nixpkgs' {attr} ({path})")
    sys.exit(NO)


if __name__ == "__main__":
    main(sys.argv[1:])
