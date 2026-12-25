# greycard (https://github.com/jessolmstead/greycard), a raw photo editor:
# `greycard-ui`, the editor, and `greycard`, its command line.
#
# Built with crane in two derivations, like packages/shell: the dependencies,
# then greycard on top of their compiled artifacts.
#
# Its AI features load ONNX Runtime at first use, from a library beside the
# executable. Upstream links that library out of pyke's static build with
# WebGPU (Dawn) by running its own ort-dylib tool, which downloads the
# archive; here the archive is fetched by Nix and put where the tool would
# have downloaded it, so the tool only unpacks and links.
{
  lib,
  craneLib,
  fetchFromGitHub,
  fetchurl,
  pkg-config,
  fontconfig,
  freetype,
  libxkbcommon,
  wayland,
  vulkan-loader,
  libGL,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  dbus,
  sqlite,
  libheif,
  stdenv,
  # rustc's -C target-cpu; hosts pass their `march`. x86-64-v3 is the floor
  # the ONNX Runtime library already has.
  targetCpu ? "x86-64-v3",
}:
let
  # Link with mold
  craneLibMold = craneLib.overrideScope (
    _: _: { stdenvSelector = p: p.stdenvAdapters.useMoldLinker p.stdenv; }
  );

  ##CHECK: github_release_newer(jessolmstead/greycard, v0.14.1)
  ## Report only, change nothing.
  version = "0.14.1";

  src = fetchFromGitHub {
    owner = "jessolmstead";
    repo = "greycard";
    tag = "v${version}";
    hash = "sha256-jqhx39DR9of1OqwxlohP7Om983rRxk2jA4RH3PwrhME=";
  };

  # crates/ort-dylib/src/main.rs: DIST for x86_64 Linux. A new ort in
  # upstream's Cargo.lock means a new archive.
  ortSha256 = "68406bc32de516ee8baeaa4c5f2de2bb0031269f19ce8b76d64988c0498b93be";
  ortArchive = fetchurl {
    url = "https://cdn.pyke.io/0/pyke:ort-rs/ms@1.28.0/x86_64-unknown-linux-gnu+webgpu.tar.lzma2";
    sha256 = ortSha256;
  };

  # What winit, Slint and wgpu dlopen at run time, so they go on the rpath;
  # libheif, greycard's own, for HEIC and HEIF.
  runtimeLibs = [
    fontconfig
    freetype
    libxkbcommon
    wayland
    vulkan-loader
    libGL
    libx11
    libxcursor
    libxi
    libxrandr
    libheif
  ];

  commonArgs = {
    inherit src version;
    pname = "greycard";
    strictDeps = true;

    # ort-dylib makes the ONNX Runtime library; built here so its
    # dependencies are among the cached ones.
    cargoExtraArgs = "--locked -p greycard-ui -p greycard-cli -p ort-dylib";

    nativeBuildInputs = [ pkg-config ];
    buildInputs = [
      fontconfig
      freetype
      libxkbcommon
      dbus
      sqlite
    ];

    env.RUSTFLAGS = "-C target-cpu=${targetCpu}";
  };

  # Upstream patches crates with copies in vendor/ (slint's femtovg renderer,
  # [patch.crates-io] in Cargo.toml). They are dependencies, so they keep
  # their real sources where crane would make every path crate a stub.
  # Without src: buildDepsOnly ignores it when dummySrc is set, and warns.
  cargoArtifacts = craneLibMold.buildDepsOnly (
    (removeAttrs commonArgs [ "src" ])
    // {
      dummySrc = craneLibMold.mkDummySrc {
        inherit src;
        extraDummyScript = ''
          if [ -d ${src}/vendor ]; then
            rm -rf $out/vendor
            cp -r ${src}/vendor $out/vendor
          fi
        '';
      };
    }
  );
in
craneLibMold.buildPackage (
  commonArgs
  // {
    inherit cargoArtifacts;
    # The workspace's tests want GPUs, camera files and the network.
    doCheck = false;

    # The library greycard-ai loads, made as scripts/ort-dylib.sh would.
    postBuild = ''
      work=target/ort-dylib/${builtins.substring 0 16 ortSha256}
      mkdir -p "$work"
      cp ${ortArchive} "$work/archive.tar.lzma2"
      ort_dylib=$(find target -path '*/release/ort-dylib' -type f | head -1)
      "$ort_dylib" --target-dir target release
    '';

    postInstall = ''
      rm $out/bin/ort-dylib
      lib=$(find target -path '*/ort-dylib/*/lib' -type d | head -1)
      install -Dm644 "$lib/libonnxruntime.so" "$lib/libwebgpu_dawn.so" -t $out/bin/

      install -Dm644 assets/greycard.desktop -t $out/share/applications/
      install -Dm644 assets/icon/greycard.svg -t $out/share/icons/hicolor/scalable/apps/
      install -Dm644 assets/icon/application-x-greycard-edit.svg -t $out/share/icons/hicolor/scalable/mimetypes/
      install -Dm644 packaging/linux/greycard.xml -t $out/share/mime/packages/
    '';

    postFixup = ''
      for f in greycard greycard-ui libwebgpu_dawn.so; do
        patchelf --add-rpath ${lib.makeLibraryPath runtimeLibs} $out/bin/$f
      done
      # pyke's Dawn links libstdc++ with no runpath of its own.
      patchelf --add-rpath ${lib.makeLibraryPath [ stdenv.cc.cc.lib ]} $out/bin/libwebgpu_dawn.so
    '';

    meta = {
      description = "Color-accurate raw photo editor";
      homepage = "https://github.com/jessolmstead/greycard";
      license = lib.licenses.gpl3Plus;
      mainProgram = "greycard-ui";
      platforms = [ "x86_64-linux" ];
    };
  }
)
