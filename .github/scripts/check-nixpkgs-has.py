#!/usr/bin/env python3
"""Does the locked nixpkgs have a package at a given attribute path?

usage: check-nixpkgs-has.py <attribute path>
  e.g. check-nixpkgs-has.py decypharr
       check-nixpkgs-has.py kdePackages.mpvqt

Evaluates the attribute in the hosts' nixpkgs (flake.lock's, with the
overlays the hosts use), without building it. A package only counts when
it evaluates to a derivation: an alias that throws (renamed or removed) is
not one.

Exit status follows the ##CHECK: convention (see checks.py):
  0  yes, 1 no, 2 unknown (bad argument or eval failure)
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# Both hosts share nixpkgs; any of them will do
PKGS = ".#nixosConfigurations.desktop.pkgs"
YES, NO, UNKNOWN = 0, 1, 2
ATTR_PATH = re.compile(r"[A-Za-z_][A-Za-z0-9_'-]*(\.[A-Za-z_][A-Za-z0-9_'-]*)*")
# true/false as JSON; tryEval catches throwing aliases, `or null` absent ones
APPLY = """path: pkgs:
  let
    lib = pkgs.lib;
    r = builtins.tryEval (lib.isDerivation (lib.attrByPath path null pkgs));
  in
  r.success && r.value
"""


def fail(msg: str):
    print(f"check-nixpkgs-has: {msg}", file=sys.stderr)
    sys.exit(UNKNOWN)


def has(attr: str) -> bool:
    path = " ".join(f'"{p}"' for p in attr.split("."))
    r = subprocess.run(
        ["nix", "eval", "--json", PKGS, "--apply", f"({APPLY}) [ {path} ]"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        fail(f"nix eval {PKGS}: {r.stderr.strip().splitlines()[-1:]}")
    out = r.stdout.strip()
    if out not in ("true", "false"):
        fail(f"nix eval gave {out!r}")
    return out == "true"


def main(argv: list[str]) -> None:
    if len(argv) != 1 or not ATTR_PATH.fullmatch(argv[0]):
        fail(__doc__.split("\n\n")[1])
    attr = argv[0]
    if has(attr):
        print(f"locked nixpkgs has the package {attr}")
        sys.exit(YES)
    print(f"locked nixpkgs has no package {attr}")
    sys.exit(NO)


if __name__ == "__main__":
    main(sys.argv[1:])
