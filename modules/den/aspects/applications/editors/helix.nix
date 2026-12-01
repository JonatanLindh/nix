{
  den.aspects.applications.editors.helix = {
    homeManager =
      { pkgs, ... }:
      {
        programs.helix = {
          enable = true;
          defaultEditor = true;
          settings = {
            theme = "monokai_pro_spectrum";
            editor.cursor-shape = {
              normal = "block";
              insert = "bar";
              select = "underline";
            };
          };
          languages.language = [
            {
              name = "nix";
              auto-format = true;
              formatter.command = "${pkgs.nixfmt}/bin/nixfmt";
            }
            {
              name = "rust";
              auto-format = true;
              formatter.command = "${pkgs.rustfmt}/bin/rustfmt";
            }
          ];
          themes = {
            autumn_night_transparent = {
              "inherits" = "autumn_night";
              "ui.background" = { };
            };
          };
        };
      };
  };
}
