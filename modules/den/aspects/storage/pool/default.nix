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
# With no drives (data and parity both empty), /srv/storage is the landing
# alone, and there's no mover or SnapRAID: services can use the pool before
# the drives are in, and nothing moves when they arrive.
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
#
# Keeping the drives asleep: reads of what's on the NVMe never touch them, and
# listing a folder or checking a file is answered from memory once it has been
# seen (the kernel keeps the drives' directory entries and inodes, and mergerfs
# lets it cache its own). Nothing outside mergerfs changes what a pool path
# shows (the mover only swaps which drive holds a file), so the caches don't go
# stale; `snapraid fix` restoring a deleted file shows within cacheTime.
{ lib, ... }:
let
  # Syncing more removals than this is more likely a dead or unmounted drive
  # than me: refuse, and leave the parity as it was
  maxRemoved = 500;

  # Seconds mergerfs lets the kernel cache a lookup or a file's attributes
  cacheTime = 60;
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
      (data == [ ]) == (parity == [ ])
    ) "<storage/pool> needs data and parity drives both, or neither";
    {
      name = "pool";
      nixos =
        {
          config,
          pkgs,
          utils,
          ...
        }:
        let
          drives = data != [ ];
          number = lib.imap1 (i: id: { inherit i id; });
          dataDirs = lib.genList (i: "/mnt/data${toString (i + 1)}") (lib.length data);
          dataMounts = map (d: "${utils.escapeSystemdPath d}.mount") dataDirs;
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
              "cache.readdir=true"
              "cache.entry=${toString cacheTime}"
              "cache.negative-entry=${toString cacheTime}"
              "cache.attr=${toString cacheTime}"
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
        lib.mkMerge [
          {
            fileSystems."/srv/storage" = mergerfs ([ landingBranch ] ++ branches) [
              # The first branch with room: the NVMe, unless it's nearly full
              "category.create=ff"
              "minfreespace=100G"
              "fsname=storage"
            ];

            systemd.tmpfiles.rules = [ "d ${landingBranch} 0755 root root -" ];

            environment.systemPackages = [ pkgs.mergerfs ];
          }

          (lib.mkIf drives {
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
              # and otherwise fill the fullest drive with room first: what's
              # new (and watched most) collects on one drive, the rest sleep
              "category.create=msplfs"
              "minfreespace=50G"
              "fsname=drives"
            ];

            # Keep directory entries and inodes cached over file contents
            # (default 100), so a listing seen once doesn't wake a drive again
            boot.kernel.sysctl."vm.vfs_cache_pressure" = 10;

            systemd.tmpfiles.rules = [
              "d /var/lib/snapraid 0700 root root -"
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
              # Every data drive mounted: one that isn't leaves an empty folder
              # on the NVMe in its place, which mergerfs would take for it
              after = [ "mnt-drives.mount" ] ++ dataMounts;
              requires = [ "mnt-drives.mount" ] ++ dataMounts;
              path = [ pkgs.rsync ];
              serviceConfig = {
                Type = "oneshot";
                ExecStart = "${lib.getExe mover} ${landingBranch} ${quarantine} /mnt/drives ${lib.escapeShellArgs pinned}";
                Nice = 19;
                IOSchedulingClass = "idle";
              };
            };

            environment.systemPackages = [ pkgs.snapraid ];
          })
        ];
    };
}
