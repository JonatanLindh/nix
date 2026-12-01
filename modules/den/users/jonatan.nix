# Me: my account on every host, and who I am to git and jj. Everything else
# I get from my hosts' aspects (host-aspects, defaults.nix).
{ __findFile, ... }:
{
  den.aspects.jonatan = {
    includes = [
      <den/primary-user> # wheel, networkmanager
      (<den/user-shell> "fish")
    ];

    # users.users.jonatan on each host
    user = {
      uid = 1000;
      description = "Jonatan Lindh";
      extraGroups = [
        "audio"
        "docker"
        "input"
        "video"
        "dialout"
        "kvm"
      ];
    };

    homeManager = {
      programs.git.settings.user = {
        name = "Jonatan Lindh";
        email = "jonatan.lindh1@gmail.com";
      };
      programs.jujutsu.settings.user = {
        name = "Jonatan Lindh";
        email = "jonatan.lindh1@gmail.com";
      };

      home.stateVersion = "26.05";
      home.enableNixpkgsReleaseCheck = false;
    };
  };
}
