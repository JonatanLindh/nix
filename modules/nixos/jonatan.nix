{ pkgs, lib, ... }:
{
  users.users.jonatan = {
    uid = 1000;
    description = "Jonatan Lindh";

    isNormalUser = true;

    extraGroups = [
      "networkmanager"
      "wheel"
      "audio"
      "docker"
      "input"
      "video"
      "dialout"
      "kvm"
    ];

    shell = pkgs.fish;

    # Allow to SSH from any host to any host
    openssh.authorizedKeys.keys = lib.mapAttrsToList (host: keys: "${keys.user} ${host}") (
      import ../../ssh-keys.nix
    );
  };
}
