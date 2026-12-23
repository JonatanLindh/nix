# Jellyfin: films, shows and music from `media`, transcoded on the host's GPU.
#
#   (<services/jellyfin> { media = "/srv/storage/media"; })
#
# The web UI is on port 8096, on the LAN and Tailscale, and at
# https://jellyfin.<host>.<domain> with services/proxy. Libraries and users
# are set up there and kept in /var/lib/jellyfin; transcoding is set here
# (it overwrites the dashboard's transcoding page at each start).
# `media` belongs to the group media, which the host's owner and Jellyfin
# are in (and later whatever else fills it). Jellyfin knows films by their
# path: keep `media` the same on every host, so /var/lib/jellyfin (users,
# watch history) can be copied from one to another.
{ domain, lib, ... }:
let
  # Each GPU vendor's transcoding: what the GPUs I have decode and encode
  gpus = {
    # RX 9070 XT (RDNA 4), from vainfo
    amd = {
      type = "vaapi";
      decode = [
        "h264"
        "hevc"
        "hevc10bit"
        "vp9"
        "av1"
      ];
      encode = [
        "hevc"
        "av1"
      ];
    };
    # UHD 730 (Xe-LP, i5-14400): no AV1 encoding
    intel = {
      type = "qsv";
      decode = [
        "h264"
        "hevc"
        "hevc10bit"
        "hevcRExt10bit"
        "hevcRExt12bit"
        "mpeg2"
        "vc1"
        "vp9"
        "av1"
      ];
      encode = [ "hevc" ];
    };
  };
  enabled = names: lib.genAttrs names (_: true);
in
{
  den.aspects.services.jellyfin =
    { media }:
    {
      name = "jellyfin";
      nixos =
        { host, ... }:
        let
          gpu = gpus.${host.gpu} or null;
        in
        {
          services.jellyfin = {
            enable = true;
            openFirewall = true;
            hardwareAcceleration = lib.mkIf (gpu != null) {
              enable = true;
              inherit (gpu) type;
              device = "/dev/dri/renderD128";
            };
            forceEncodingConfig = true;
            transcoding = lib.mkIf (gpu != null) {
              enableHardwareEncoding = true;
              hardwareDecodingCodecs = enabled gpu.decode;
              hardwareEncodingCodecs = enabled gpu.encode;
            };
          };

          # Tone mapping HDR goes through ROCm's OpenCL, which needs the
          # compute device too; the module only allows the render node
          systemd.services.jellyfin.serviceConfig.DeviceAllow = lib.mkIf (host.gpu == "amd") [
            "/dev/kfd rw"
          ];

          services.nginx.virtualHosts."jellyfin.${host.name}.${domain}".locations."/" = {
            proxyPass = "http://127.0.0.1:8096";
            proxyWebsockets = true;
          };

          users.groups.media = { };
          users.users.jellyfin.extraGroups = [ "media" ];
          users.users.${host.owner}.extraGroups = [ "media" ];
          # setgid: what's created inside stays in the group
          systemd.tmpfiles.rules = [ "d ${media} 2775 ${host.owner} media -" ];
        };
    };
}
