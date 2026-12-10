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
{
  __findFile,
  inputs,
  lib,
  ...
}:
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

      # The board's fan controller (nct6798, reached through ASUS's WMI), so
      # its curves can go below the BIOS's 20%. fan-curves writes them to the
      # chip at boot, which follows them on its own from then on: from the
      # CPU's temperature (temp_sel 8, PECI), as the BIOS's do. Measured
      # 2026-12-10, pwm out of 255:
      #   1  CPU cooler (FROZN A620): 500 rpm at 20 and below, stops at 5 and
      #      only starts again from 15, so its curve never goes below 25
      #   2  case fans, 4 Arctic P14 Pro on one hub (front ×2, rear, bottom
      #      onto the SAS card): 285 rpm at 0, never stop
      # When the SAS drives are in, the case fans should follow their
      # temperature too, which the chip can't see.
      boot.kernelModules = [ "nct6775" ];

      systemd.services.fan-curves =
        let
          # pwm channel: pwm to start a stopped fan, and up to 5 points of
          # [ °C pwm ]. Below the first point's temperature the chip holds
          # the first point's pwm, so that's the lowest it goes. (Its floor
          # setting doesn't stick: written 25, it reads back 0.)
          fans = {
            "1" = {
              start = 40;
              curve = [
                [
                  40
                  25
                ]
                [
                  55
                  51
                ]
                [
                  70
                  128
                ]
                [
                  80
                  200
                ]
                [
                  90
                  255
                ]
              ];
            };
            "2" = {
              start = 40;
              curve = [
                [
                  40
                  0
                ]
                [
                  55
                  25
                ]
                [
                  70
                  80
                ]
                [
                  80
                  180
                ]
                [
                  90
                  255
                ]
              ];
            };
          };
          write = n: fan: ''
            echo ${toString fan.start} >"$h/pwm${n}_start"
            ${lib.concatImapStrings (i: point: ''
              echo ${toString (builtins.elemAt point 0 * 1000)} >"$h/pwm${n}_auto_point${toString i}_temp"
              echo ${toString (builtins.elemAt point 1)} >"$h/pwm${n}_auto_point${toString i}_pwm"
            '') fan.curve}
            echo 5 >"$h/pwm${n}_enable" # the chip's curve (Smart Fan IV)
          '';
        in
        {
          description = "Set the fan controller's curves";
          wantedBy = [ "multi-user.target" ];
          after = [ "systemd-modules-load.service" ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
          };
          script = ''
            name=$(grep -lx nct6798 /sys/class/hwmon/hwmon*/name)
            h=''${name%/name}
            ${lib.concatStrings (lib.mapAttrsToList write fans)}
          '';
        };

      zramSwap.enable = true;

      system.stateVersion = "27.05"; # initial nixos state
    };
  };
}
