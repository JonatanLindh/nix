# The desktop shell (packages/shell): bars, panels, launcher, notifications,
# the drag shelf and its tools, screenshots. The flake package `shell`, and on
# the user's side its service and the applets and programs it relies on.
# Hyprland binds reach it through `shell msg <command>` (hyprland/lua/general.lua), Dolphin
# through its Shelf context menu (below).
# The shelf's state is in ~/.local/state/shelf.
# Anything saved to ~/AddToShelf is moved onto the shelf.
{ inputs, phone, ... }:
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
    nixos =
      {
        host,
        pkgs,
        config,
        ...
      }:
      let
        # `lan-expose <open|close|run> <lan port>:<host>:<port>`, for the unit below: opens the
        # LAN port in the firewall (a rule tagged with the instance, so closing never touches
        # anyone else's), or forwards it to host:port.
        lanExpose = pkgs.writeShellApplication {
          name = "lan-expose";
          runtimeInputs = [
            config.networking.firewall.package
            pkgs.socat
          ];
          text = ''
            IFS=: read -r lan host port <<<"$2"
            number='^[0-9]{1,5}$'
            if ! [[ $lan =~ $number && $port =~ $number && $host =~ ^[A-Za-z0-9.][A-Za-z0-9.-]*$ ]] \
              || ((lan < 1 || lan > 65535 || port < 1 || port > 65535)); then
              echo "lan-expose: expected <lan port>:<host>:<port>, got '$2'" >&2
              exit 2
            fi
            rule=(nixos-fw -p tcp --dport "$lan" -m comment --comment "lan-expose $2" -j nixos-fw-accept)
            case $1 in
              open) iptables -w -C "''${rule[@]}" 2>/dev/null || iptables -w -I "''${rule[@]}" ;;
              close) while iptables -w -D "''${rule[@]}" 2>/dev/null; do :; done ;;
              run) exec socat TCP4-LISTEN:"$lan",fork,reuseaddr TCP:"$host":"$port" ;;
              *) exit 2 ;;
            esac
          '';
        };
      in
      {
        # The lock screen checks the password with PAM, as this service.
        security.pam.services.shell-lock = { };

        # The network panel's "Exposed to LAN" (services/lan_expose.rs): each forward is an
        # instance, lan-expose@<lan port>:<host>:<port>, e.g. a Tailscale device's Jellyfin
        # as lan-expose@8096:100.110.60.46:8096. Started only by hand, so gone after a reboot.
        # A firewall reload (a switch) rebuilds nixos-fw without the rule, so it's put back.
        systemd.services."lan-expose@" = {
          description = "Forward LAN port to %i";
          after = [
            "network.target"
            "firewall.service"
          ];
          partOf = [ "firewall.service" ];
          unitConfig.ReloadPropagatedFrom = "firewall.service";
          serviceConfig = {
            ExecStartPre = "+${lanExpose}/bin/lan-expose open %i";
            ExecStart = "${lanExpose}/bin/lan-expose run %i";
            ExecReload = "+${lanExpose}/bin/lan-expose open %i";
            ExecStopPost = "+${lanExpose}/bin/lan-expose close %i";
            # socat exits 128+SIGTERM when stopped; that's a clean stop, not a failure.
            SuccessExitStatus = [ 143 ];
            DynamicUser = true;
            AmbientCapabilities = [ "CAP_NET_BIND_SERVICE" ];
            CapabilityBoundingSet = [ "CAP_NET_BIND_SERVICE" ];
            NoNewPrivileges = true;
            ProtectSystem = "strict";
            ProtectHome = true;
            PrivateTmp = true;
            RestrictAddressFamilies = [
              "AF_INET"
              "AF_INET6"
              "AF_UNIX"
            ];
          };
        };

        # The owner may start and stop those (and forget failed ones) without a password, and
        # no other unit.
        security.polkit.extraConfig = ''
          polkit.addRule(function (action, subject) {
            if (action.id == "org.freedesktop.systemd1.manage-units" &&
                subject.user == "${host.owner}" &&
                /^lan-expose@[^/]+\.service$/.test(action.lookup("unit") || "") &&
                ["start", "stop", "restart", "reset-failed"].indexOf(action.lookup("verb")) >= 0) {
              return polkit.Result.YES;
            }
          });
        '';
      };

    homeManager =
      {
        self',
        pkgs,
        config,
        ...
      }:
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

        # The hosts pinned to the bar, as pills between the clock and the status icons (the
        # machine itself is left out). `peer` is the Tailscale name, which gives online/offline
        # and is where dropped files go (Taildrop). `wake` sends a Wake-on-LAN packet from
        # the router (OpenWrt's etherwake, over ssh on its Tailscale address). `kdeconnect` is
        # the phone's KDE Connect device id (battery, ping, sharing).
        xdg.configFile."shell/hosts.json".text = builtins.toJSON {
          hosts = [
            {
              name = "desktop";
              peer = "desktop";
              icon = "desktop";
              wake = {
                ssh = "router";
                interface = "br-lan";
                mac = "a0:ad:9f:7d:e4:04";
              };
            }
            {
              name = "xps";
              peer = "xps";
              icon = "laptop";
            }
            {
              name = "phone";
              inherit (phone) peer kdeconnect;
              icon = "phone";
            }
          ];
        };

        # The lock screen's backgrounds: hyprpaper's wallpapers, by monitor (blurred).
        xdg.configFile."shell/lock.json".text = builtins.toJSON {
          wallpapers = map (w: {
            inherit (w) monitor path;
          }) config.services.hyprpaper.settings.wallpaper;
        };

        # The jj repos the launcher's `@` (and `shell msg task`) can start a background Claude
        # Code task in: each runs Claude Code in herdr, in a jj workspace of its own, shown in
        # the bar's Claude panel, where its change can be applied (put before the working copy).
        xdg.configFile."shell/agents.json".text = builtins.toJSON {
          repos = [
            {
              name = "nix";
              path = "~/nix";
            }
          ];
        };

        # The shell as an MCP server for Claude Code (`shell mcp`): the pinned hosts (wake,
        # send files, the phone), the shelf, the calendar, notifications, and Claude sessions
        # and background tasks.
        programs.claude-code.mcpServers.shell = {
          command = "${shell}/bin/shell";
          args = [ "mcp" ];
        };

        # Claude's browser (packages/shell/src/services/browser.rs): before each Claude in
        # Chrome call, `shell browser-hook` starts the browser out of sight if it isn't running,
        # waits until its extension can answer, tells the bar's pill what the call does and
        # brings the call's tab to the front; after it, `shell browser-hook post` learns the tabs
        # from the answer. A plugin of its own, so ~/.claude/settings.json stays the user's.
        programs.claude-code.plugins.shell-browser = pkgs.runCommand "claude-code-shell-browser" { } ''
          install -Dm644 ${pkgs.writeText "plugin.json" (builtins.toJSON { name = "shell-browser"; })} \
            $out/.claude-plugin/plugin.json
          install -Dm644 ${
            pkgs.writeText "hooks.json" (
              builtins.toJSON {
                hooks.PreToolUse = [
                  {
                    matcher = "mcp__claude-in-chrome__.*";
                    hooks = [
                      {
                        type = "command";
                        command = "${shell}/bin/shell browser-hook";
                        # Starting the browser waits up to 25 s.
                        timeout = 60;
                      }
                    ];
                  }
                ];
                hooks.PostToolUse = [
                  {
                    matcher = "mcp__claude-in-chrome__.*";
                    hooks = [
                      {
                        type = "command";
                        command = "${shell}/bin/shell browser-hook post";
                        timeout = 10;
                      }
                    ];
                  }
                ];
              }
            )
          } $out/hooks/hooks.json
        '';

        # Dolphin's context menu → Shelf: add or move the selected files, or take in what's
        # waiting in ~/AddToShelf (a folder copied in, which its watch doesn't catch). Two
        # service menus, one for any files and one for folders, sharing the submenu. Plasma 6
        # only loads executable ones.
        xdg.dataFile = {
          "kio/servicemenus/shelf.desktop" = {
            executable = true;
            text = ''
              [Desktop Entry]
              Type=Service
              MimeType=all/all;
              Actions=add;move;
              X-KDE-Submenu=Shelf

              [Desktop Action add]
              Name=Add to shelf
              Icon=list-add
              Exec=${shell}/bin/shell msg shelf-add %F

              [Desktop Action move]
              Name=Move to shelf
              Icon=transform-move
              Exec=${shell}/bin/shell msg shelf-move %F
            '';
          };
          "kio/servicemenus/shelf-sync.desktop" = {
            executable = true;
            text = ''
              [Desktop Entry]
              Type=Service
              MimeType=inode/directory;
              Actions=sync;
              X-KDE-Submenu=Shelf

              [Desktop Action sync]
              Name=Take in ~/AddToShelf now
              Icon=view-refresh
              Exec=${shell}/bin/shell msg shelf-sync
            '';
          };
        };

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
