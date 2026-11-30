# The desktop session: system side and my home side. Hosts with a screen
# include it; a server wouldn't.
{ den, ... }:
{
  den.aspects.graphical = {
    includes = [ den.aspects.hyprland ];
    nixos.imports = [ ../modules/nixos/graphical ];
    provides.to-users.homeManager.imports = [ ../modules/home/graphical ];
  };
}
