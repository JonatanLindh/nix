# The desktop shell (packages/shell): bars, panels, launcher, notifications,
# the drag shelf and its tools, screenshots. The flake package `shell`, and on
# the user's side its service and the applets and programs it relies on.
# Hyprland binds reach it through `shell msg <command>` (hyprland/lua/general.lua).
# The shelf's state is in ~/.local/state/shelf.
{ inputs, ... }:
{
  # Builds the shell's dependencies in a derivation of their own, so a change
  # to the shell doesn't rebuild them.
  flake-file.inputs.crane.url = "github:ipetkov/crane";

  perSystem =
    { pkgs, ... }:
    {
      packages.shell = import ../../../../packages/shell { inherit pkgs inputs; };
    };

  den.aspects.graphical.shell = {
    homeManager =
      { self', pkgs, ... }:
      let
        shell = self'.packages.shell;
      in
      {
        home.packages = [
          shell
        ]
        ++ (with pkgs; [
          pavucontrol # the sound panel's "Sound settings…"
          networkmanagerapplet # nm-connection-editor, the network panel's "Network settings…"
          gradia # screenshot editor (annotations, OCR), opened from the screenshot notification
          wf-recorder # screen recordings from the capture overlay
          imagemagick # crops screenshots out of the overlay's frozen frame
          libnotify # notify-send, for the screenshot notification and its actions
        ]);

        # Tray icons over StatusNotifierItem, which the bar's tray shows.
        xsession.preferStatusNotifierItems = true;

        services = {
          network-manager-applet.enable = true;
        };

        systemd.user.services.shell = {
          Unit = {
            Description = "Desktop shell";
            PartOf = [ "graphical-session.target" ];
            After = [ "graphical-session.target" ];
          };
          Service = {
            ExecStart = "${shell}/bin/shell";
            Restart = "on-failure";
            RestartSec = 1;
          };
          Install.WantedBy = [ "graphical-session.target" ];
        };
      };
  };
}
