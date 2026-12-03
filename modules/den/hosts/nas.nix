# The NAS: i5-14400 (UHD 730), 32 GB, a 1 TB NVMe for the system and app data,
# and 6×4 TB SAS drives for storage: 4 data and 2 parity (storage/pool), spun
# down when idle (hardware/hdd).
#
# Not installed yet. Install with nixos-anywhere, which partitions the NVMe
# (disko, below) and copies in the host key that sshHostKey and sops expect:
#   nixos-anywhere --flake .#nas --extra-files <dir with etc/ssh/ssh_host_ed25519_key> \
#     --generate-hardware-config nixos-generate-config hosts/nas/hardware-configuration.nix root@<ip>
{ __findFile, inputs, ... }:
let
  # The SAS drives by their /dev/disk/by-id name (`ls /dev/disk/by-id | grep -v part`
  # on the machine). TODO: the real names once they're in it
  drives = {
    data = [
      "CHANGEME-data1"
      "CHANGEME-data2"
      "CHANGEME-data3"
      "CHANGEME-data4"
    ];
    parity = [
      "CHANGEME-parity1"
      "CHANGEME-parity2"
    ];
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

      zramSwap.enable = true;

      system.stateVersion = "27.05"; # initial nixos state
    };
  };
}
