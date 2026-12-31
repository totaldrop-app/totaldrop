# Linux: sending from the file manager

Select one or more files and folders in the file manager and right-click,
and "Send with TotalDrop" appears (#303, the first step of #54). TotalDrop
opens, or its open window comes to the front; the selection is listed on
the Send screen. If the app is open, no second window opens; the selection
is added to the open window (`linux/src/instance.rs`), which uses the
launch's activation token on Wayland (`XDG_ACTIVATION_TOKEN`).

| File manager | How | Comes with the package |
| --- | --- | --- |
| Dolphin (KDE Plasma) | A KIO service menu, `/usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop` | Yes |
| Nautilus / Files (GNOME, Omarchy) | A nautilus-python extension, `/usr/share/nautilus-python/extensions/totaldrop_nautilus.py` | Yes; `nautilus-python` (Arch, Fedora) or `python3-nautilus` (Debian) must be installed |
| Nemo (Cinnamon) | `/usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action` | Yes |
| Thunar (Xfce) | A Send To desktop entry, `/usr/share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop` | Yes |
| PCManFM / PCManFM-Qt (LXQt, LXDE) | A DES-EMA action, `/usr/share/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop` | Yes |
| Pantheon Files (elementary OS) | A Contractor service menu, `/usr/share/contractor/app.totaldrop.TotalDrop.contract` | Yes |
| Caja (MATE) | A caja-python extension, `/usr/share/caja-python/extensions/totaldrop_caja.py` | Yes; `python-caja` (Arch) or `python3-caja` (Debian, Fedora) must be installed |
| All | "Open with → Other application" and drag and drop onto the window | Yes |

The menus appear only for local files; they do not appear for network
locations (SFTP, SMB) or items in the Trash, because TotalDrop reads the
file from disk.

The selection reaches the app without running a shell: Dolphin, Nautilus,
Pantheon Files and Caja pass the desktop entry's URIs (`%U`),
PCManFM and Thunar pass local paths (`%F`), and Nemo gives every address in double
quotes (`Quote=double`; GLib does not encode the characters `'`, `$`, `&`,
`(`, `)` in file addresses). Files whose names start with `-` or contain
spaces, quotes or `;` are not split and are not mistaken for options; the
tests in `linux/src/instance.rs` and the generator's tests check this. In
Dolphin the item appears in the menu itself, not in the "Actions" submenu
(`X-KDE-Priority=TopLevel`). In Nautilus and Caja, items in the "Recent"
view can be sent too.

## Why "every file type" is not registered

The desktop entry registers only `totaldrop://` links. Registering every
file type (`application/octet-stream`, `inode/directory`) could, on
systems with little configuration (a bare Hyprland), make TotalDrop the
default opener for unknown files and folders: `xdg-open folder` would open
TotalDrop. TotalDrop still appears in the "Open with → Other application"
list.

## KDE Share menu (`Purpose`)

In Dolphin, TotalDrop integrates via a top-level KIO service menu
(`/usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop`,
`X-KDE-Priority=TopLevel`) rather than KDE's **Share** submenu
(`KF6::Purpose`). `KF6::Purpose` requires loading an in-process C++ plugin
(`.so`) linked against the host KDE Frameworks ABI directly into Dolphin
and Gwenview, which a standalone Rust binary and sandboxed Flatpak cannot
ship without pulling KDE Frameworks runtime dependencies onto non-KDE
systems. The KIO service menu is pure declarative `.desktop` metadata and
places "Send with TotalDrop" directly in Dolphin's top-level context menu.

## Flatpak

Flatpak does not let an app add itself to other programs' menus; in the
Flatpak release only "Open with" and drag and drop work.
`packaging/linux/install.sh` does not install the menu files under the
`/app` prefix. When both packages are installed and the Flatpak window is
already open, a file-manager menu from the distribution package hands its
paths over to that window (#351); if the Flatpak sandbox cannot read one,
the Send screen says so and points to **Add files** (which grants portal
access) or closing the Flatpak window and launching the distribution package
instead (#357).

## Thunar custom actions

TotalDrop ships a **Send To** entry (`/usr/share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop`)
that works out of the box with no per-user configuration. If you also want
a top-level custom action in Thunar's right-click menu (`~/.config/Thunar/uca.xml`),
add it via Edit → Configure custom actions → +:

- Name: Send with TotalDrop
- Command: `totaldrop-desktop %F` (Thunar quotes every path; because the
  paths start with `/`, they are not mistaken for options)
- Icon: `app.totaldrop.TotalDrop`
- On the appearance conditions tab: file pattern `*`, every type and
  "Directories" ticked.

## Keyboard shortcut

Settings → **Keyboard shortcut** registers a desktop-wide `send-clipboard`
action through `org.freedesktop.portal.GlobalShortcuts`
(`linux/src/shortcuts.rs`, #54). At startup TotalDrop opens a portal session
and reads `ListShortcuts` without opening any system dialog; clicking **Set
shortcut** or **Change shortcut** binds `send-clipboard` and opens the
desktop's shortcut configuration dialog (such as KDE Plasma System Settings
or GNOME Settings). Pressing the assigned shortcut brings TotalDrop to the
front on the Send screen with the clipboard's text filled in (waiting for
Wayland focus before reading the clipboard when needed); nothing is sent
until the user clicks **Create code**. Trigger descriptions returned by the
portal are sanitized with `totaldrop_l10n::reveal_controls` and rendered
left to right. If the desktop portal closes the session with `Closed` (for
example during a portal restart or update), TotalDrop cancels any in-flight
shortcut request and recreates the session with bounded exponential backoff
(1 s to 30 s) without requiring an app restart. Recovery from a portal that
exits abruptly without emitting `Closed` requires watching the D-Bus name
owner and is tracked in #640.

On desktops whose `GlobalShortcuts` portal has no interactive shortcut
picker (`xdg-desktop-portal-hyprland` on Hyprland and Omarchy, which
exposes portal version 1) or where no `GlobalShortcuts` portal is running
(such as Sway or Xfce), Settings immediately shows the command to bind in
the desktop or window manager (`totaldrop-desktop --screen=clipboard`, or
`flatpak run app.totaldrop.TotalDrop --screen=clipboard` for the Flatpak).
Because `xdg-desktop-portal-hyprland` v1 requires an active `BindShortcuts`
call per session rather than exposing passive `ListShortcuts` registrations,
TotalDrop does not call `BindShortcuts` at startup on Hyprland/Omarchy; use
the `exec` binding below, which works whether TotalDrop is open or closed.

**Hyprland** (`~/.config/hypr/hyprland.conf`):

```ini
# System package (.deb, .rpm, Arch)
bind = SUPER SHIFT, V, exec, totaldrop-desktop --screen=clipboard

# Flatpak
bind = SUPER SHIFT, V, exec, flatpak run app.totaldrop.TotalDrop --screen=clipboard
```

**Omarchy** (`~/.config/hypr/bindings.conf`):

```ini
# System package
bindd = SUPER SHIFT, V, Send clipboard with TotalDrop, exec, totaldrop-desktop --screen=clipboard

# Flatpak
bindd = SUPER SHIFT, V, Send clipboard with TotalDrop, exec, flatpak run app.totaldrop.TotalDrop --screen=clipboard
```

## Texts

The menu texts and the desktop entry's name, comment and search keywords
come from the `desktop*` keys in `l10n/app` (`sendTitle` and
`receiveTitle` in the desktop entry's "Send files" and "Receive files"
actions). The summary, introduction paragraph and feature items that
software centres (Discover, GNOME Software, Flathub) show come from the
`metainfo*` keys: in the metainfo file, only the block between the
`GENERATED` comments is generated, and the release notes are written by
hand (#324). When a text changes:

```sh
node tools/desktop-entries.mjs write
```

CI (`node --test tools/test-desktop-entries.mjs`) fails if the generated
files do not match the ARB files. The Nautilus extension's logic is
written by hand; only the text table between the `GENERATED` lines is
generated.

On every PR that touches the Linux area and on every release, CI checks in
every package it builds (Arch; .deb and .rpm for x86-64 and ARM64) that the
three menu files are in place, that Nautilus's Python bindings
(`nautilus-python` on Arch and Fedora, `python3-nautilus` on Debian) are
written as only recommended, not required, and that the Flatpak has no menus
(`packaging/check-package-contents.sh`, #319). The container in which the
package is read with the distribution's own tool is the one it was built
in with `packaging/build.sh`:

```sh
packaging/build.sh deb
packaging/check-package-contents.sh dist/packages/totaldrop_*.deb
```

## Manual trial

Before every release, on a system with the package installed:

1. KDE Plasma (Dolphin), Hyprland/Omarchy (Nautilus), GNOME (Nautilus) and,
   if possible, Cinnamon (Nemo): select a file, several files and a folder,
   right-click and choose "Send with TotalDrop". Try it with TotalDrop
   closed and open, separately.
2. Try files named `-a "b".txt` and `Bob's (1) & $x.txt`, and a folder with
   Turkish characters.
3. Look at the menu text with the system language set to Turkish and to
   Arabic.
4. Right-click TotalDrop in the taskbar or the launcher and try "Send
   files" and "Receive files".
5. In Dolphin, look at a local file from other views too: the desktop
   (`desktop:/`), recently used (`recentlyused:/`) and Baloo search. If the
   menu shows, check that it sends the right file; if not, write it here as
   a known limit (it depends on whether KF6 checks `url()` or
   `mostLocalUrl()` for `X-KDE-Protocols=file`).
6. If the menu does not work in Nautilus, the reason is in the log:
   `journalctl --user -b | grep TotalDrop`.

Nautilus reads the menu only after a restart: `nautilus -q`.
