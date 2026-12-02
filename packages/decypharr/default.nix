# Decypharr: a qBittorrent API for Sonarr and Radarr that hands torrents to a
# debrid service (TorBox) and downloads the result. The web UI's built assets
# are committed upstream, so this is the Go build alone.
{
  lib,
  buildGoModule,
  fetchFromGitHub,
  fuse3,
}:
buildGoModule (finalAttrs: {
  pname = "decypharr";
  version = "2.7.2";

  src = fetchFromGitHub {
    owner = "sirrobot01";
    repo = "decypharr";
    tag = "v${finalAttrs.version}";
    hash = "sha256-SXEGn5pWBxRPVvGHt2pHCMFnikj+eGKfi9guXcEZDvI=";
  };

  vendorHash = "sha256-Bmxe/vl1HfXSOm5qypDfAH35DIiS+1vnnZxCoQj+zNE=";

  # cgo: libutp, the C++ yEnc decoder and cgofuse. cgofuse looks for headers
  # in /usr/include and dlopens libfuse when mounting (download mode never
  # does), so it gets fuse3's headers here and no library.
  env = {
    CGO_ENABLED = 1;
    CGO_CFLAGS = "-I${lib.getDev fuse3}/include/fuse3";
  };
  tags = [ "fuse3" ];

  subPackages = [ "." ];
  ldflags = [
    "-s"
    "-w"
    "-X github.com/sirrobot01/decypharr/pkg/version.Version=${finalAttrs.version}"
    "-X github.com/sirrobot01/decypharr/pkg/version.Channel=stable"
  ];

  meta = {
    description = "qBittorrent and SABnzbd API for Sonarr and Radarr, backed by debrid services";
    homepage = "https://github.com/sirrobot01/decypharr";
    license = lib.licenses.mit;
    mainProgram = "decypharr";
    platforms = lib.platforms.linux;
  };
})
