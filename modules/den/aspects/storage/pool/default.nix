# Storage on spinning drives that sleep: SnapRAID parity over Btrfs data
# drives, pooled by mergerfs, with new files landing on the NVMe first.
#
#   (<storage/pool> {
#     data = [ <by-id> … ];
#     parity = [ <by-id> … ];
#     landing = "/mnt/landing";
#     pinned = [ "downloads" ];  # optional: folders whose files stay on the NVMe
#   })
#
# /srv/storage    what services and shares use: new files go to `landing`
#                 (the NVMe, so writing wakes nothing), reads find a file on
#                 whichever drive holds it, and only that drive spins up
# /mnt/drives     the data drives alone, which the nightly mover fills
# /mnt/dataN      one data drive (Btrfs); its files are in pool/
# landing         on the NVMe; its files are in pool/, and .moving/ is the
#                 mover's (mover.py)
# /mnt/parityN    one parity drive (XFS)
#
# Nightly: the mover takes what landed on the NVMe to the drives (without
# ever losing a write to a file it moves: see mover.py), except what's in a
# `pinned` folder or hardlinked to it (what a torrent client seeds, which
# would otherwise wake a drive for every peer's request), then
# SnapRAID syncs parity from a Btrfs snapshot of each data drive. Until that
# sync a new or changed file is protected by nothing but the NVMe, and a
# deleted one can still be restored (`snapraid fix -f <path>`). Btrfs checks
# every read against its checksums, so a rotted file fails instead of being
# served, and `snapraid fix` repairs it from parity; the weekly scrub reads
# what's not read otherwise.
{ lib, ... }:
let
  # Syncing more removals than this is more likely a dead or unmounted drive
  # than me: refuse, and leave the parity as it was
  maxRemoved = 500;
in
{
  den.aspects.storage.pool =
    {
      data,
      parity,
      landing,
      pinned ? [ ],
    }:
    assert lib.assertMsg (
      data != [ ] && parity != [ ]
    ) "<storage/pool> needs at least one data and one parity drive";
    {
      name = "pool";
      nixos =
        { config, pkgs, ... }:
        let
          number = lib.imap1 (i: id: { inherit i id; });
          dataDirs = lib.genList (i: "/mnt/data${toString (i + 1)}") (lib.length data);
          branches = map (d: "${d}/pool") dataDirs;
          landingBranch = "${landing}/pool";
          quarantine = "${landing}/.moving";

          disk = id: content: {
            type = "disk";
            device = "/dev/disk/by-id/${id}";
            content = {
              type = "gpt";
              partitions.main = {
                size = "100%";
                inherit content;
              };
            };
          };

          mergerfs = branches: options: {
            device = lib.concatStringsSep ":" branches;
            fsType = "fuse.mergerfs";
            options = [
              "allow_other"
              "moveonenospc=true"
              "cache.files=partial"
              "dropcacheonclose=true"
              "func.getattr=newest"
              "nofail"
            ]
            ++ map (b: "x-systemd.wants-mounts-for=${b}") branches
            ++ options;
          };

          mover = pkgs.writers.writePython3Bin "storage-mover" {
            flakeIgnore = [
              "E501" # long lines
              "W503" # line break before an operator (pycodestyle's own advice now)
            ];
          } (builtins.readFile ./mover.py);

          sync = pkgs.writeShellApplication {
            name = "snapraid-sync-guarded";
            runtimeInputs = with pkgs; [
              snapraid
              gawk
            ];
            text = builtins.readFile ./sync.sh;
          };
        in
        {
          disko.devices.disk =
            lib.listToAttrs (
              map (
                { i, id }:
                lib.nameValuePair "data${toString i}" (
                  disk id {
                    type = "btrfs";
                    extraArgs = [
                      "-f"
                      "-L"
                      "data${toString i}"
                    ];
                    # A subvolume, so SnapRAID can snapshot it
                    subvolumes."@data" = {
                      mountpoint = "/mnt/data${toString i}";
                      mountOptions = [
                        "noatime"
                        "nofail"
                      ];
                    };
                    postMountHook = "mkdir -p ${config.disko.rootMountPoint}/mnt/data${toString i}/pool";
                  }
                )
              ) (number data)
            )
            // lib.listToAttrs (
              map (
                { i, id }:
                lib.nameValuePair "parity${toString i}" (
                  disk id {
                    type = "filesystem";
                    format = "xfs";
                    extraArgs = [
                      "-f"
                      "-L"
                      "parity${toString i}"
                    ];
                    mountpoint = "/mnt/parity${toString i}";
                    mountOptions = [
                      "noatime"
                      "nofail"
                    ];
                  }
                )
              ) (number parity)
            );

          fileSystems."/mnt/drives" = mergerfs branches [
            # Keep a folder (an album, a season) on one drive where possible,
            # so reading it wakes one drive
            "category.create=mspmfs"
            "minfreespace=50G"
            "fsname=drives"
          ];
          fileSystems."/srv/storage" = mergerfs ([ landingBranch ] ++ branches) [
            # The first branch with room: the NVMe, unless it's nearly full
            "category.create=ff"
            "minfreespace=100G"
            "fsname=storage"
          ];

          systemd.tmpfiles.rules = [
            "d /var/lib/snapraid 0700 root root -"
            "d ${landingBranch} 0755 root root -"
            "d ${quarantine} 0700 root root -"
          ]
          ++ map (b: "d ${b} 0755 root root -") branches;

          services.snapraid = {
            enable = true;
            dataDisks = lib.listToAttrs (lib.imap1 (i: d: lib.nameValuePair "d${toString i}" "${d}/") dataDirs);
            parityFiles = lib.imap1 (
              i: _: "/mnt/parity${toString i}/snapraid.${lib.optionalString (i > 1) "${toString i}-"}parity"
            ) parity;
            # One per data drive and one on the NVMe
            contentFiles = [
              "/var/lib/snapraid/snapraid.content"
            ]
            ++ map (d: "${d}/snapraid.content") dataDirs;
            exclude = [
              "*.unrecoverable"
              "/lost+found/"
              ".Trash-*/"
            ];
            # Sync from a Btrfs snapshot of each data drive (SnapRAID 15+)
            extraConfig = "snapshot";
            sync.interval = "02:00";
            # 8% of the array each week, the default: all of it every ~3 months
            scrub.interval = "Mon *-*-* 05:00:00";
          };

          systemd.services.snapraid-sync = {
            # Empty the NVMe onto the drives first
            wants = [ "storage-mover.service" ];
            after = [ "storage-mover.service" ];
            serviceConfig = {
              ExecStart = lib.mkForce "${lib.getExe sync} ${toString maxRemoved}";
              # Deleting the previous snapshot needs CAP_SYS_ADMIN
              CapabilityBoundingSet = lib.mkForce "CAP_DAC_OVERRIDE CAP_FOWNER CAP_SYS_ADMIN";
            };
          };
          systemd.services.snapraid-scrub.serviceConfig.CapabilityBoundingSet =
            lib.mkForce "CAP_DAC_OVERRIDE CAP_SYS_ADMIN";

          systemd.services.storage-mover = {
            description = "Move what landed on the NVMe onto the drives";
            after = [ "mnt-drives.mount" ];
            requires = [ "mnt-drives.mount" ];
            path = [ pkgs.rsync ];
            serviceConfig = {
              Type = "oneshot";
              ExecStart = "${lib.getExe mover} ${landingBranch} ${quarantine} /mnt/drives ${lib.escapeShellArgs pinned}";
              Nice = 19;
              IOSchedulingClass = "idle";
            };
          };

          environment.systemPackages = [
            pkgs.mergerfs
            pkgs.snapraid
          ];
        };
    };
}
