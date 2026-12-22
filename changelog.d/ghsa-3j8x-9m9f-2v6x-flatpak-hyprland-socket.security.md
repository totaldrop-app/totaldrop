- **Linux:** The Flatpak no longer reaches Hyprland's control socket. A
  read-only grant still let code in the sandbox send commands to Hyprland
  and so run programs outside it; the app now reads the corner rounding
  from Hyprland's configuration files instead (GHSA-3j8x-9m9f-2v6x).
