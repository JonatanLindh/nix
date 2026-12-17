{
  lib,
  craneLib,
  rustPlatform,
  fetchFromGitHub,
  pkg-config,
  makeWrapper,
  libqalculate,
  tailscale,
  pkgs,
  wayland,
  libxkbcommon,
  vulkan-loader,
  libGL,
  fontconfig,
  dbus,
  pam,
  pipewire,
}:

# Built with crane in two derivations: the dependencies, rune among them (from Cargo.toml,
# Cargo.lock and the pinned rune alone), then the shell on top of their compiled artifacts. A
# change to the shell's own sources only rebuilds the second.
let
  # Link with mold
  craneLibMold = craneLib.overrideScope (
    _: _: { stdenvSelector = p: p.stdenvAdapters.useMoldLinker p.stdenv; }
  );

  rune = import ./rune.nix { inherit fetchFromGitHub; };

  # rune opens these with dlopen, so they go on the binary's rpath rather than only being linked.
  runtimeLibs = [
    wayland
    libxkbcommon
    vulkan-loader
    libGL
    fontconfig
    pipewire
  ];

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../src
      ../assets
    ];
  };

  commonArgs = {
    inherit src;
    strictDeps = true;

    # Where Cargo.toml's path dependency looks for rune; both derivations need it.
    postPatch = ''
      mkdir -p .patched
      ln -sfn ${rune} .patched/rune
    '';

    nativeBuildInputs = [
      pkg-config
      # pipewire-sys generates its bindings with bindgen, which needs libclang.
      rustPlatform.bindgenHook
    ];

    # PAM checks the lock screen's password.
    buildInputs = runtimeLibs ++ [
      dbus
      pam
    ];
  };

  # Named "shell-deps" by crane.
  cargoArtifacts = craneLibMold.buildDepsOnly commonArgs;
in
craneLibMold.buildPackage (
  commonArgs
  // {
    inherit cargoArtifacts;
    # The tests run in development (cargo test); the package only needs the binary.
    doCheck = false;

    nativeBuildInputs = commonArgs.nativeBuildInputs ++ [ makeWrapper ];

    # qalc for the launcher's calculator, and what the shelf's tools run (./shelf-tools.nix).
    postFixup = ''
      patchelf --add-rpath ${lib.makeLibraryPath runtimeLibs} $out/bin/shell
      wrapProgram $out/bin/shell \
        --prefix PATH : ${lib.makeBinPath ([ libqalculate ] ++ import ./shelf-tools.nix pkgs)} \
        --suffix PATH : ${lib.makeBinPath [ tailscale ]}
    '';

    meta = {
      description = "Hyprland desktop shell on rune: bar, panels, launcher, notifications, shelf, screenshots";
      mainProgram = "shell";
      platforms = lib.platforms.linux;
    };
  }
)
