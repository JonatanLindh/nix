This is a NixOS + home-manager flake for several hosts (desktop, xps, nas).
flake.lock was just updated and the configuration now fails to
evaluate, evaluates with warnings, or its Hyprland config no longer
passes the new Hyprland's `--verify-config`.

Run `.github/scripts/eval-hosts.sh` to reproduce. It evaluates both
hosts, checks each host's generated Hyprland config with that
host's Hyprland, and writes the output to eval-desktop.log and
eval-xps.log.

Fix the files so that both hosts evaluate without errors and
without evaluation warnings and the Hyprland config check passes,
then re-run the script to confirm.

Rules:
- Errors come first. Only fix warnings caused by this repository's
  own files (deprecated or renamed options it sets). Leave warnings
  that come from upstream modules or flake inputs, and list them in
  your summary instead.
- Make the smallest change that keeps the existing behaviour. The
  usual cause is an option or package that was renamed, moved or
  removed upstream; find the replacement in the nixpkgs or
  home-manager source under /nix/store and use it.
- Hyprland is nixpkgs' release, and a new release can change its
  Lua config API. The config lives in modules/den/aspects/graphical/hyprland/
  (lua/*.lua and the .nix files). The check's output names the new
  Hyprland's API stubs (share/hypr/stubs) and example config
  (share/hypr/hyprland.lua); read those for the replacement. The
  Hyprland source is nixpkgs' `hyprland.src`.
  The check only proves the config loads; keybind callbacks and
  dispatchers run later, so check the names you use against the
  stubs as well.
- Do not get the config to evaluate by deleting or disabling
  functionality. If something has no replacement, leave it broken
  and explain why in your final message.
- Do not edit flake.lock, flake.nix (generated from the modules'
  `flake-file.inputs`; do not change those either),
  hardware-configuration.nix or anything under .github/.
- Leave `##CHECK:` comments and the `##` lines under them alone.
- You can only evaluate, not build. Do not claim the result builds.
- Do not commit; the workflow commits your changes.

When done, write a short summary of what broke and what you changed
(or why you could not fix it) to claude-summary.md in the repo root.
It is shown in the pull request and is not committed.
