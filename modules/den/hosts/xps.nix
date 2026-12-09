# The XPS laptop: Intel iGPU with an NVIDIA dGPU (PRIME offload).
{ __findFile, ... }:
{
  den.hosts.x86_64-linux.xps = {
    gpu = "nvidia";
    march = "tigerlake"; # i7-11800H
    sshHostKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPBlJX30Dr29k/14BddoWWrpoTBk7MLjrrojR2zGuagD";
    nixDaemonKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIERzLVJj4DEbWkZrMjIyDrqITntUYAVx1n8+V7Ws1W/8";
    remoteBuilder = "desktop";
    users.jonatan.sshKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAYZiCozfeIMXyScCxQY3tnayaBxk51/wsrgGZGPYxZu";
  };

  den.aspects.xps = {
    includes = [
      <roles/default>
      (<core/tmp> "ram")
      <roles/workstation>
      <roles/dev>
      <roles/gaming>
      <hardware/laptop>
    ];

    nixos =
      { pkgs, ... }:
      {
        imports = [ ../../../hosts/xps/hardware-configuration.nix ];

        boot = {
          # Linux 7.3+ breaks nvidia-open dGPU runtime D3 ("Not supported"): kthreads
          # now start in a nullfs root, so the driver's probe can't open the PCI
          # sysfs config file. Pinned to the 6.18 LTS until the driver is fixed.
          ##CHECK: github_issue_closed(NVIDIA/open-gpu-kernel-modules, 1507)
          ## The fix must also be in the driver nixpkgs ships: compare the release
          ## that fixed it with config.hardware.nvidia.package.version (modules/den/aspects/hardware/gpu.nix
          ## uses nvidiaPackages.latest). If it is, switch back to
          ## pkgs.linuxPackages_latest and drop this comment; if not, report only.
          kernelPackages = pkgs.linuxPackages_6_18;

          # WiFi speed is slow and crashes by default (https://bugzilla.kernel.org/show_bug.cgi?id=213381)
          # Tuning based on iwlwifi reference(https://wiki.archlinux.org/title/Network_configuration/Wireless#iwlwifi)
          # power_save=0: the driver turned it back on at every reconnect, overriding
          # TLP's WIFI_PWR_ON_AC=off; incoming traffic then waited for the card to wake
          # (60% loss, up to 600 ms on the LAN). TLP still decides AC vs battery.
          extraModprobeConfig = "options iwlwifi power_save=0 11n_disable=8";

          kernelParams = [
            "snd_intel_dspcfg.dsp_driver=3"
            "i915.enable_fbc=1"
            "i915.enable_guc=3"
          ];
        };

        # The dGPU sleeps unless an app is offloaded to it (nvidia-offload)
        hardware.nvidia = {
          powerManagement = {
            enable = true;
            finegrained = true;
          };
          prime = {
            intelBusId = "PCI:0:2:0";
            nvidiaBusId = "PCI:1:0:0";
            offload = {
              enable = true;
              enableOffloadCmd = true;
            };
          };
        };

        hardware.graphics.extraPackages = [ pkgs.intel-media-driver ];

        services.resolved.enable = true;
        # Runtime PM "on" while on AC would keep the dGPU's root port awake and block D3cold
        services.tlp.settings.RUNTIME_PM_DENYLIST = "00:01.0";

        system.stateVersion = "24.05"; # initial nixos state
      };
  };
}
