# The NAS: i5-14400 (UHD 730), 32 GB, a 1 TB NVMe for the system and app data,
# and 6×4 TB SAS drives for storage: 4 data and 2 parity (storage/pool), spun
# down when idle (hardware/hdd).
#
# Installed with nixos-anywhere from the minimal ISO, which partitions the
# NVMe (disko, below) and copies in the host key that sshHostKey and sops
# expect. A reinstall wipes the NVMe; it needs that key (or a new one, then
# `just sops-config` and `sops updatekeys secrets/common.yaml`):
#   nixos-anywhere --flake .#nas --extra-files <dir with etc/ssh/ssh_host_ed25519_key> \
#     --generate-hardware-config nixos-generate-config hosts/nas/hardware-configuration.nix nixos@<ip>
#
# Until the drives are in, `drives` is empty: /srv/storage is the NVMe alone.
# To add them (disko's format only creates what isn't there, so the NVMe and
# anything already formatted are left alone):
#   1. On the NAS, `sudo hdd-check` (hardware/hdd): their by-id names, and
#      whether to reformat or test them first. Fill them in below.
#   2. Deploy, then create their file systems:
#        nixos-rebuild switch --flake .#nas --target-host nas --sudo
#        ssh nas sudo $(nix build --print-out-paths .#nixosConfigurations.nas.config.system.build.formatScript)
#      (`nix copy --to ssh://nas` that path first if the NAS doesn't have it.)
#   3. Reboot, so the drives mount and get their pool/ folders before the
#      pools start, then run the first `sudo snapraid sync` by hand.
{ __findFile, inputs, ... }:
let
  # The SAS drives by their /dev/disk/by-id name (`sudo hdd-check` on the
  # machine): 4 data, 2 parity. Empty until they're in (see above)
  drives = {
    data = [ ];
    parity = [ ];
  };
in
{
  flake-file.inputs.disko = {
    url = "github:nix-community/disko";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  den.hosts.x86_64-linux.nas = {
    gpu = "intel";
    march = "raptorlake"; # i5-14400
    sshHostKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB77OvE0+N6Jsmd3hppqeKd4lSBLm67a7ls3FDcsnn5R";
    hdds = drives.data ++ drives.parity;
    users.jonatan = { };
  };

  den.aspects.nas = {
    includes = [
      <roles/default>
      (<core/tmp> "disk")
      <hardware/firmware>
      <hardware/hdd>
      (<storage/pool> (
        drives
        // {
          landing = "/mnt/landing";
          # What a torrent client seeds stays on the NVMe until it's removed
          # there; then its library hardlink moves alone
          pinned = [ "downloads" ];
        }
      ))
      (<services/jellyfin> { media = "/srv/storage/media"; })
    ];

    nixos = {
      imports = [
        inputs.disko.nixosModules.disko
        ../../../hosts/nas/hardware-configuration.nix
      ];

      # The NVMe: EFI system partition, and btrfs for the rest, with
      # subvolumes so app data can be snapshotted and backed up on its own
      disko.devices.disk.nvme = {
        type = "disk";
        device = "/dev/disk/by-id/nvme-Samsung_SSD_990_1TB_S819NT0LA84105B";
        content = {
          type = "gpt";
          partitions = {
            ESP = {
              size = "1G";
              type = "EF00";
              content = {
                type = "filesystem";
                format = "vfat";
                mountpoint = "/boot";
                mountOptions = [ "umask=0077" ];
              };
            };
            root = {
              size = "100%";
              content = {
                type = "btrfs";
                extraArgs = [ "-f" ];
                subvolumes =
                  let
                    options = [
                      "compress=zstd"
                      "noatime"
                    ];
                  in
                  {
                    "@root" = {
                      mountpoint = "/";
                      mountOptions = options;
                    };
                    "@home" = {
                      mountpoint = "/home";
                      mountOptions = options;
                    };
                    "@nix" = {
                      mountpoint = "/nix";
                      mountOptions = options;
                    };
                    "@log" = {
                      mountpoint = "/var/log";
                      mountOptions = options;
                    };
                    # Where new files in /srv/storage land (storage/pool)
                    "@landing" = {
                      mountpoint = "/mnt/landing";
                      mountOptions = options;
                    };
                    # Services' state (databases, metadata, thumbnails), so
                    # browsing a library doesn't wake the drives
                    "@appdata" = {
                      mountpoint = "/var/lib";
                      mountOptions = options;
                    };
                  };
              };
            };
          };
        };
      };

      # Wi-Fi from a USB dongle until it's on Ethernet. The network is in
      # /etc/wpa_supplicant/imperative.conf on the machine (from
      # `wpa_passphrase`, installed with --extra-files), not here: the repo is
      # public. Remove this, and that file, once it's wired.
      networking.wireless.enable = true;

      zramSwap.enable = true;

      system.stateVersion = "27.05"; # initial nixos state
    };
  };
}
