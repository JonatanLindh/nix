# GPU vendor support. Each host gets the one its `gpu` names (hosts/).
{ den, ... }:
{
  den.aspects.hardware.gpu = {
    amd = {
      nixos = {
        nixpkgs = {
          config.rocmSupport = true;
          overlays = [ (_: prev: { btop = prev.btop.override { rocmSupport = true; }; }) ];
        };
        hardware.amdgpu = {
          initrd.enable = true;
          # ROCm's OpenCL, with the ICD file programs find it by
          opencl.enable = true;
        };
      };
    };

    # Quick Sync (VA-API, oneVPL) and OpenCL, e.g. for Jellyfin's transcoding
    intel = {
      nixos =
        { pkgs, ... }:
        {
          hardware.graphics.extraPackages = with pkgs; [
            intel-media-driver
            vpl-gpu-rt
            intel-compute-runtime
          ];
        };
    };

    nvidia = {
      nixos =
        { pkgs, config, ... }:
        {
          nixpkgs.overlays = [ (_: prev: { btop = prev.btop.override { cudaSupport = true; }; }) ];
          services.xserver.videoDrivers = [ "nvidia" ];
          boot.kernelModules = [ "nvidia-uvm" ];
          hardware = {
            graphics.extraPackages = [ pkgs.nvidia-vaapi-driver ];
            nvidia = {
              open = true;
              modesetting.enable = true;
              nvidiaSettings = true;
              package = config.boot.kernelPackages.nvidiaPackages.latest;
            };
          };
        };
    };
  };

  den.policies.gpu = { host, ... }: [ (den.lib.policy.include den.aspects.hardware.gpu.${host.gpu}) ];
  den.schema.host.includes = [ den.policies.gpu ];
}
