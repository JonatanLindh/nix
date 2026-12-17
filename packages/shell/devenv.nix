{
  pkgs,
  lib,
  ...
}:

let
  # rune opens these with dlopen at runtime.
  runtimeLibs = with pkgs; [
    wayland
    libxkbcommon
    vulkan-loader
    libGL
    fontconfig
    pipewire
  ];

  rune = import ./nix/rune.nix { inherit (pkgs) fetchFromGitHub; };
in
{
  claude.code.enable = true;

  languages.rust = {
    enable = true;
    mold.enable = true;
  };

  packages =
    with pkgs;
    [
      pkg-config
      dbus
      pam # the lock screen checks the password with PAM
      libqalculate # qalc, for the launcher's calculator
    ]
    ++ import ./nix/shelf-tools.nix pkgs
    ++ runtimeLibs;

  env.LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
  # pipewire-sys generates its bindings with bindgen, which needs libclang.
  env.LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";

  # .patched/rune is the pinned rune (./nix/rune.nix). To work against a local checkout
  # instead, point the link at it (`ln -sfn ~/Dev/rune-upstream .patched/rune`); entering the
  # shell again puts it back. Store files all have the same mtime, so Cargo can't see rune
  # change: when the link moves, rune is cleaned so the next build compiles it again.
  enterShell = ''
    mkdir -p .patched
    if [ "$(readlink .patched/rune)" != "${rune}" ]; then
      ln -sfn ${rune} .patched/rune
      cargo clean -p rune >/dev/null 2>&1 || true
    fi
  '';
}
