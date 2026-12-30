- **Linux (Flatpak):** Read and watch KDE Plasma theme colours and animation
  settings live through the desktop Settings portal (`org.kde.kdeglobals.*`)
  instead of a read-only `kdeglobals` bind mount, and search `XDG_DATA_DIRS`
  for GTK themes so installed Flathub `org.gtk.Gtk3theme.*` extensions work
  inside the sandbox (#299).
