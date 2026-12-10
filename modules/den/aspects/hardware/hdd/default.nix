# Spinning drives (the host's `hdds`): spun down after idleTime without access,
# and watched by SMART without waking them. `sudo hdd-check` vets drives
# before they're used (check.sh): sector format, SMART, by-id names.
{ lib, ... }:
let
  idleTime = 15 * 60;
in
{
  den.aspects.hardware.hdd = {
    nixos =
      { host, pkgs, ... }:
      let
        disks = map (id: "/dev/disk/by-id/${id}") host.hdds;
      in
      {
        # The drives' own standby timers are often off or ignored on SAS, so
        # hd-idle stops them. `-p 3` (standby) matters for SAS: with the default
        # a stopped SAS drive doesn't spin up again on access.
        systemd.services.hd-idle = lib.mkIf (disks != [ ]) {
          description = "Spin down idle hard drives";
          wantedBy = [ "multi-user.target" ];
          serviceConfig = {
            ExecStart = lib.concatStringsSep " " (
              [
                (lib.getExe pkgs.hd-idle)
                "-i 0" # other disks: never
              ]
              ++ map (d: "-a ${d} -i ${toString idleTime} -c scsi -p 3") disks
            );
            Restart = "always";
          };
        };

        # `-n standby`: skip a check while the drive sleeps, rather than wake it.
        # Self-tests do wake them: short weekly and long monthly, early in the
        # morning. The rest (the NVMe) is found by autodetect.
        services.smartd = {
          enable = true;
          devices = map (d: {
            device = d;
            options = "-a -n standby,q -s (S/../../7/03|L/../01/./04)";
          }) disks;
        };

        environment.systemPackages = [
          pkgs.hd-idle
          pkgs.sdparm
          pkgs.sg3_utils
          pkgs.smartmontools
          (pkgs.writeShellApplication {
            name = "hdd-check";
            runtimeInputs = with pkgs; [
              gawk
              sg3_utils
              smartmontools
              util-linux
            ];
            text = builtins.readFile ./check.sh;
          })
        ];
      };
  };
}
