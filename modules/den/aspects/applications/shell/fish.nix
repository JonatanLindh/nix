# Interactive fish: prompt, history, navigation, ls, direnv. The login shell
# itself is set per user (user-shell battery).
{
  den.aspects.applications.shell.fish = {
    homeManager = {
      programs = {
        fish = {
          enable = true;
          shellInitLast = ''
            fish_add_path $HOME/.cargo/bin
          '';
          shellAbbrs = {
            g = "git";
            sw = "nh os switch";
          };
          shellAliases = {
            zed = "zeditor";
          };
          functions = {
            o = {
              body = "uwsm-app -- xdg-open $argv &>/dev/null &; disown";
              description = "Open file detached via uwsm";
            };
          };
        };

        bash.enable = true;

        starship = {
          enable = true;
          settings = { };
        };

        atuin = {
          enable = true;
          flags = [ "--disable-up-arrow" ];
        };

        zoxide = {
          enable = true;
          enableFishIntegration = true;
          options = [ "--cmd cd" ];
        };

        eza = {
          enable = true;
          git = true;
          icons = "auto";
          extraOptions = [
            "--group-directories-first"
            "-l"
          ];
        };

        direnv = {
          enable = true;
          nix-direnv.enable = true;
          enableBashIntegration = true;
          enableFishIntegration = true;
        };

        nix-index = {
          enable = true;
          enableFishIntegration = true;
        };
      };
    };
  };
}
