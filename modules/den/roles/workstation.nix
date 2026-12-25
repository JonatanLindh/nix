# A machine I sit at: Hyprland, sound, Bluetooth and desktop apps.
{ __findFile, ... }:
{
  den.aspects.roles.workstation = {
    includes = [
      <hardware/audio>
      <hardware/bluetooth>
      <hardware/firmware>
      <hardware/printing>

      <graphical/session>
      <graphical/sddm>
      <graphical/hyprland>
      <graphical/shell>
      <graphical/style>
      <graphical/style/qt>
      <graphical/style/fonts>
      <graphical/mime>
      <graphical/clipboard>

      <applications/browsers>
      <applications/files>
      <applications/gnome>
      <applications/media>
      <applications/graphics>
      <applications/messaging>
      <applications/terminals/ghostty>
      <applications/shell/zellij>
      <applications/shell/rex/client>
      <applications/security/onepassword>
      <applications/flatpak>
      <applications/localsend>
      <applications/chalmers>
    ];
  };
}
