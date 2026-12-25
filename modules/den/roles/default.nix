# Every host includes this: the system itself, and the terminal tools I want
# wherever I log in. GPU support and remote builds come from policies that
# read the host's facts (hardware/gpu.nix, core/remote-build.nix).
{ __findFile, ... }:
{
  den.aspects.roles.default = {
    includes = [
      <core/boot>
      <core/nix>
      <core/home-manager>
      <core/localization>
      <core/system>
      <core/perf>
      <core/ssh>
      <core/tailscale>
      <core/secrets>

      <applications/shell/fish>
      <applications/shell/utils>
      <applications/shell/rex>
      <applications/dev/git>
      <applications/editors/helix>
    ];
  };
}
