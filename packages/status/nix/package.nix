# Built with crane in two derivations, like packages/shell: the dependencies,
# then the app on top of their compiled artifacts.
#
# Topcoat's build wants two things it would otherwise download: the Tailwind
# CLI, given to build.rs in TAILWIND_CLI, and assets by URL, of which there are
# none (the fonts are in crates/web/assets). `topcoat asset bundle` finds the
# assets in the built binary and copies them beside it, where it loads them.
{
  lib,
  craneLib,
  tailwindcss_4,
  topcoat-cli,
}:
let
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
    ];
  };

  commonArgs = {
    inherit src;
    pname = "status";
    version = "0.1.0";
    strictDeps = true;
    TAILWIND_CLI = lib.getExe tailwindcss_4;
  };

  cargoArtifacts = craneLib.buildDepsOnly commonArgs;
in
assert lib.assertMsg
  ((lib.importTOML ../Cargo.toml).workspace.dependencies.topcoat.version == "=${topcoat-cli.version}")
  "packages/status: topcoat in Cargo.toml must be nixpkgs' topcoat-cli's version, ${topcoat-cli.version}";
craneLib.buildPackage (
  commonArgs
  // {
    inherit cargoArtifacts;

    nativeBuildInputs = [ topcoat-cli ];

    # The binary beside its assets, and a link to it in bin
    postInstall = ''
      mkdir -p $out/libexec/status
      topcoat asset bundle --release --package status --out $out/libexec/status/assets
      mv $out/bin/status $out/libexec/status/status
      ln -s ../libexec/status/status $out/bin/status
    '';

    meta = {
      description = "Requests, downloads, streams and health of the home server";
      mainProgram = "status";
      platforms = lib.platforms.linux;
    };
  }
)
