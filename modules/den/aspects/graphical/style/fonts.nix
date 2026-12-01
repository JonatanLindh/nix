{
  den.aspects.graphical.style.fonts = {
    nixos =
      { pkgs, ... }:
      {
        fonts = {
          packages = with pkgs; [
            noto-fonts
            noto-fonts-cjk-sans
            noto-fonts-color-emoji
            corefonts
            vista-fonts
            inter
            geist-font # the shell (Geist + Geist Mono)
            newcomputermodern # the launcher calculator's typeset results (New Computer Modern Math, as in Typst)
            nerd-fonts.symbols-only
            nerd-fonts.fira-code
            nerd-fonts.jetbrains-mono
          ];

          fontconfig = {
            enable = true;
            # Anything asking for "monospace" follows this.
            defaultFonts.monospace = [ "JetBrainsMono Nerd Font" ];
          };
        };
      };
  };
}
