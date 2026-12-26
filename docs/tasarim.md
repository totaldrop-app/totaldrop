# Design rules

The full brand book lives in the TotalDrop design system. This file holds the binding rules to follow when writing code. Its public summary is the site's brand page (`site/public/brand/`, totaldrop.app/brand); when a rule for the mark, colour, type or buttons changes, that page and the downloadable files (`site/tools/brand-files.mjs --png`) are updated in the same PR.

## 1. Match the system one hundred percent

On every platform, TotalDrop looks like part of that system. Colour, the light or dark theme, the accent colour, the text scale, icons and window behaviour come from the system. The Aurora fallback palette is used in an app only when the operating environment exposes no theme colours at all; on the website, the Mineral surface and colour system is used ([decision 0022](kararlar/0022-mineral-web-design-system.md)) with the Monochrome Ink **Beam Drop** mark ([decision 0030](kararlar/0030-monochrome-beam-drop-mark.md), with the single hardware-camera exception of the always-dark Android QR viewfinder, [decision 0023](kararlar/0023-android-qr-camera-scanner.md)).

When you change the system theme, the app switches to the new theme without a restart.

| Environment | Colour source | Control style and icons | Window |
|---|---|---|---|
| Android 15 and later | Material You (dynamic_color) | Material 3; Expressive pieces as the official `material_ui` package brings them ([decision 0011](kararlar/0011-android-material-3-expressive.md)). Enabled today: the icon buttons (Settings, Paste, Remove, Back, Close): pressing turns them into a rounded square, and with "Remove animations" on, the change is instant | System |
| Omarchy | `~/.local/state/omarchy/current/theme/colors.toml`; read again live when the theme changes | Fusion, colours from the theme | Hyprland draws it; the app draws no frame of its own |
| Hyprland (without Omarchy) | The Qt palette if there is one (hyprqt6engine or qt6ct); otherwise the GTK theme (`gtk.css` by the `gtk-theme` name, with `~/.config/gtk-4.0/gtk.css` on top), light/dark and the accent from the portal (the theme's own accent wins if it has one) | The system Qt style, otherwise Fusion in the GTK manner | Hyprland draws it |
| KDE Plasma | Plasma's Qt palette and `kdeglobals` (accent included) | `org.kde.desktop` (qqc2-desktop-style), Breeze icons | KWin draws it (server-side decorations) |
| GNOME and others | On GNOME the libadwaita palette, elsewhere the GTK theme; on both, `~/.config/gtk-4.0/gtk.css` on top. Light/dark and the accent from the portal; if `gtk.css` gives an accent, it wins. Read again live when the theme or `gtk.css` changes | Fusion in the GTK manner (buttons, fields and switches are drawn like GTK, icons in the text colour) | System |

After every change, this is checked with screenshots in all of these environments, in the light and the dark theme.

### Planned / sibling-repository platforms

The Windows 11 app is developed and screenshot-tested in the sibling [`totaldrop-app/totaldrop-windows`](https://github.com/totaldrop-app/totaldrop-windows) repository ([decision 0016](kararlar/0016-windows-microsoft-store.md), [decision 0025](kararlar/0025-modular-repositories.md)); monorepo UI pull requests do not owe Windows screenshots until a `windows/` app lives in this repository.

| Environment | Colour source | Control style and icons | Window |
|---|---|---|---|
| Windows 11 (x86-64 & ARM64, planned — [0016](kararlar/0016-windows-microsoft-store.md)) | WinUI 3 / Windows App SDK 1.8: Fluent 2 system brushes, live accent and high contrast (`UISettings`, `ThemeSettings`) | Native WinUI 3 Fluent 2 controls, `Segoe UI Variable`, `Segoe Fluent Icons`, dual-theme File Explorer context menu icons | `MicaBackdrop` with `DesktopAcrylicBackdrop` and solid Fluent 2 fallback; `AppWindowTitleBar` tall custom title bar with dynamic LTR/RTL DPI insets and neutral Fluent 2 caption buttons |

**Flatpak Hyprland rounding ([#770](https://github.com/totaldrop-app/totaldrop/issues/770), [#938](https://github.com/totaldrop-app/totaldrop/pull/938)):** Inside Flatpak, Hyprland's runtime IPC socket (`xdg-run/hypr`) is intentionally not mounted because read-only bind mounts do not block `connect()`/`write()` on Unix sockets. TotalDrop instead reads `decoration { rounding = N }` from read-only plain config files (`xdg-config/hypr:ro` and confined Omarchy `source =` paths) and watches those files for reloads, so both colour theme switches and Hyprland corner rounding changes update live in Flatpak and Snap.

**Fallback bundle exception (AppImage and portable `.tar.gz`, approved by `@ozdil`, 6 December 2026, [#761](https://github.com/totaldrop-app/totaldrop/issues/761)):** Native distribution packages (`.deb`, `.rpm`, Arch `.pkg.tar.zst`, and Flatpak) are the primary Linux installs and satisfy the full native system-theme rule above, including `org.kde.desktop` / `qqc2-desktop-style` and Breeze icons on KDE Plasma. Universal `.AppImage` and portable desktop `.tar.gz` bundles (`packaging/appimage/`) are fallback formats for systems without a native package: because they bundle a self-contained Debian 13 Qt 6.8 runtime, loading host KDE/Qt style plugins built against a different Qt ABI crashes startup. `AppRun` therefore isolates Qt to the bundled `Fusion` control style and `xdgdesktopportal` platform theme (never loading unbundled host plugins), while TotalDrop's QML theme layer (`linux/src/theme/`) continues to follow Plasma, Hyprland, Omarchy, and GNOME light/dark palettes, accent colours, and live theme switches from `kdeglobals`, `colors.toml`, `gtk.css`, and the portal.

**Snap strict-confinement note (`packaging/snap/snapcraft.yaml`, [#762](https://github.com/totaldrop-app/totaldrop/issues/762)):** The strictly confined Snap uses the `kde-neon-6` runtime extension and resolves host theme files (`kdeglobals`, `gtk-3.0`, `gtk-4.0`, `hypr`, `themes`, `omarchy`) via `$SNAP_REAL_HOME` (`linux/src/theme/host.rs`) through read-only `personal-files` plugs, with the `xdg-desktop-portal` providing light/dark preference and accent colour. On local `--dangerous` installs before Snap Store auto-connection approval, connecting `host-theme-config` and `totaldrop-downloads` (`snap connect totaldrop:host-theme-config`, `snap connect totaldrop:totaldrop-downloads`) enables full host theme and `~/Downloads/TotalDrop` access; without those plugs connected, the portal palette and Fusion style act as the fallback.

### Language and region

The language, the regional formats and the text direction also come from the system ([decision 0008](kararlar/0008-diller-ve-bolgeler.md)):

- The interface opens in the system's preferred language; if there is no translation, it falls back to the closest variant, and if there is none, to English.
- Numbers and sizes are formatted by the regional setting, plurals by the rules of the language shown. The code does not use `toStringAsFixed`, a hand-written decimal separator, or hand-written plurals such as "1 file / 2 files".
- In right-to-left languages (Arabic, Persian, Hebrew, Urdu) the layout is mirrored. Icons that show a direction (the back arrow) are mirrored; the mark and logos are not.
- Text boxes grow with long translations: in German and Finnish, text can be 30–40% longer than in English; no fixed width is given.
- The transfer code and the verification words are shown in English in every language and isolated left to right (in Flutter `Directionality(textDirection: ltr)` and FSI…PDI inside a sentence; in Qt kept out of `LayoutMirroring`). Automatic capitalisation and correction are off in the code field.
- File names from the other side enter a sentence with direction isolation; the directional control characters in them are made visible. Byte sizes and `done / total` progress labels stay direction-isolated so right-to-left locales never reorder numbers and units, and file-name rows align to the layout's start edge while keeping each name's own reading direction ([#493](https://github.com/totaldrop-app/totaldrop/issues/493)).

Besides the light and the dark theme, interface changes are tried in at least one right-to-left language (Arabic) and one CJK language (Japanese).

## 2. The mark: Beam Drop

Under [decision 0030](kararlar/0030-monochrome-beam-drop-mark.md), TotalDrop's web, Android, Linux, brand, social, and press identity uses the **Beam Drop** mark in **Monochrome Ink** (replacing the initial violet **Köşe** mark in [#839](https://github.com/totaldrop-app/totaldrop/issues/839) and [#840](https://github.com/totaldrop-app/totaldrop/issues/840)).

- **Construction (a 112-unit canvas):** an upright geometric droplet (`70 × 84.5` units) formed from a base circle centred at `(56, 62.5)` with radius `35` and 90° tangents rising from `(31.25, 37.75)` and `(80.75, 37.75)` to apex `(56, 13.00)`, cleanly bisected by a 45° negative-space transfer beam (`x + y = 118.5`, `9.5` units perpendicular width) separating the upper-left sender half from the lower-right receiver half. Canonical path: `M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z`.
- **Done state:** when the files have arrived, the two halves unite into the intact droplet (`M56.00 13.00L80.75 37.75A35.00 35.00 0 1 1 31.25 37.75Z`) with a centred inverse check (`M41 63L52 74L72 52`).
- **Colours (Monochrome Ink):** Obsidian Ink (`#14161D`) on light grounds (`16.8:1` on `#F7F7F5`), Chalk White (`#F2F4F8`) on dark grounds (`17.2:1` on `#0F1116`). One flat solid colour; no shadow, gradient, blur, or outline.
- **App icon & press tile:** the Chalk White mark (`#F2F4F8`) centred on an Obsidian Ink (`#14161D`) rounded squircle (`0.68` scale, `rx="28"` on the `128 × 128` desktop squircle; `0.59` scale on Android's `108 dp` adaptive launcher canvas so the apex stays `25.37 dp` from centre, `> 10 dp` inside the `72 dp` circle mask; square opaque tile for `apple-touch-icon.png`).
- **Clear space and minimum size:** keep at least `21` units of clear space on every side (`112`-unit grid, landing exactly on `[0, 112]` horizontally); minimum size is `16 px` (browser tab favicon). The same vector path works at every scale.
- **Never:** fill in or delete the 45° diagonal beam, stretch or squash the droplet out of proportion, put it in an unapproved frame or ring, apply gradients/shadows/outlines, rotate it at rest, or place it on low-contrast or busy imagery.
- **Direction:** upright in every script; never mirrored in right-to-left languages (the diagonal beam always slopes from bottom-left to top-right).

### Motion

On the website, the **Beam Drop** mark stays completely motionless (the former Phone → PC fluid-physics hero animation from [decision 0030](kararlar/0030-monochrome-beam-drop-mark.md) was retired in #985).

The homepage instead opens with a short **opening splash** (#987), about `2.4 s`, at most once per browser session. Three beats share one cell: *encrypted end to end* (a file name turns into cipher blocks and back), *anonymous by design* (Account, Email and Phone number are struck out; "No account. No email. No phone number."), and *on every platform* (a text row of platform names, generated by `site/tools/stores.mjs` from `site/stores/stores.json`; a platform is full contrast only while one of its store channels is available or in beta, the rest are dimmed with a "coming soon" note). Then the overlay fades and lifts away to reveal the page. Rules:

- The copy stays truthful: no "fully anonymous" or "untraceable" claims, and liveness comes only from the store directory.
- `lang.js` turns it on before first paint (`html[data-splash="on"]`) only on the homepage, and only when `sessionStorage` works and the session flag is not yet set. The flag is written first, so a reload or Back never replays it.
- The overlay is `aria-hidden` and holds nothing focusable. Any pointer, wheel, touch or key dismisses it; `app.js` also removes it at the end of the reveal, after a `3 s` failsafe, or on a back/forward-cache restore. The reveal ends `visibility: hidden` on its own, so the page is never blocked even if `app.js` fails.
- It never plays with reduced motion, without scripting, or in print. The page does not scroll-lock behind it.
- All text comes from the 35 language catalogs; platform and file names stay `lang="en"`. `site/tools/check-layout-320.mjs` seeks every beat at 320 px in all 35 languages.

In the native Android (`app/lib/ui/core/mark.dart`) and Linux (`linux/qml/Mark.qml`) apps, the upright droplet never rotates while a transfer is running. Instead, it plays the **Beam Pulse** animation (`2.4 s` loop): the two halves breathe apart diagonally across the 45° transfer beam to `2.0` units per axis over `0.8 s`, close back to `0` over `0.8 s` on `cubic-bezier(0.65, 0, 0.35, 1)`, and rest at `0` for `0.8 s`. The mark stays motionless when idle, when `done` (unified droplet with inverse check), or when reduced motion is enabled.

## 3. Colour and surfaces: Mineral on the web, system in the apps

Following Dieter Rams, every surface and colour token has one job. No drop shadows, gradients, glass blur or glow are used: surfaces are separated by tonal contrast (`bg`, `surface`, `bg-raised`) and 1 px hairlines (`rule`).

On the website (`site/public/styles.css`, [decision 0022](kararlar/0022-mineral-web-design-system.md), [decision 0030](kararlar/0030-monochrome-beam-drop-mark.md)), neutral **Mineral** grounds, **Monochrome Ink** mark tokens (`#14161D` / `#F2F4F8`), and Cobalt interactive accents keep reading calm and high-contrast:

| Token | Light | Dark | Role |
|---|---|---|---|
| `--mark` | `#14161D` (Obsidian Ink) | `#F2F4F8` (Chalk White) | The **Beam Drop** mark (`16.8:1` light, `17.2:1` dark on `bg`) |
| `--bg` | `#F7F7F5` (Alabaster) | `#0F1116` (Obsidian) | Page ground and `<meta name="theme-color">` |
| `--surface` | `#FFFFFF` (Paper) | `#161922` (Graphite) | Cards, code specimens, app frames and comparison tables |
| `--bg-raised` | `#EEEEEC` (Stone) | `#1E222E` (Slate) | Recessed code blocks, quiet chips and secondary blocks |
| `--rule` | `#DFDFE2` | `#282E3D` | 1 px structural hairlines (decorative separation) |
| `--outline` | `#646A78` | `#8790A1` | Borders of buttons, fields and selects (5.0:1+ on `bg`) |
| `--text` | `#14161D` | `#F2F4F8` | Primary text and headings (16.8:1 light, 17.2:1 dark on `bg`) |
| `--text-2` | `#4A4F5C` | `#A3ABB9` | Secondary descriptions, captions and metadata (7.6:1 light, 8.2:1 dark on `bg`) |
| `--accent` | `#1E47B8` (Cobalt) | `#7DB4FF` (Ice Cobalt) | Primary action, links, active states and focus ring (7.4:1 light, 8.9:1 dark on `bg`) |
| `--accent-soft` | `#E7EEFC` | `#182642` | Quiet wash for active badges and highlights |
| `--on-accent` | `#FFFFFF` | `#0B1220` | Label on an `--accent` fill (7.9:1 light, 8.8:1 dark) |
| `--success` | `#0B6E4F` | `#6EE7B7` | Verified or completed state, always paired with a word or icon |
| `--error` | `#B81D24` | `#FCA5A5` | Error state, always paired with a word or icon |

In the native apps, when an environment provides no system palette at all, the built-in `Aurora` fallback (`linux/qml/Theme.qml`, `app/`) remains available; downloadable web/social/press logo lockups (`site/tools/brand-files.mjs`) use the Monochrome Ink `#14161D` / `#F2F4F8` **Beam Drop** mark with matching Bricolage Grotesque wordmarks.

## 4. Web typography, controls and responsive grid

- **Typefaces:** `Bricolage Grotesque` (700, 800, tight negative tracking on headings; zero letter-spacing in Arabic-script languages) for display headings, transfer codes, step numbers and the wordmark; `Atkinson Hyperlegible` (400, 700) for body copy, buttons and tables so `I`, `l` and `1` stay unmistakable. Both are self-hosted `.woff2` files under the SIL Open Font License; system fonts take over for scripts outside Latin.
- **Hierarchy and measure:** running prose stays at or under `44rem` (`65ch`); tabular numerals (`font-variant-numeric: tabular-nums`) are used wherever counts, sizes, percentages or prices align.
- **Buttons and touch targets:** one filled `--accent` button per view; secondary actions use a 1 px `--outline` border with no fill; inline actions (such as copying a command) use bold `--accent` text. Every interactive control meets at least a `44 × 44 px` target (`48 px` height on primary/secondary buttons) and shows a `3 px` `--accent` `:focus-visible` ring `3 px` out.
- **Architectural corners:** Mineral v2 replaces pill buttons and oversized card radii with a restrained scale: `8 px` (`--r-box`: inputs, code boxes, progress bars, nav drawer items), `10 px` (`--r-btn`: buttons and primary nav actions), `12 px` (`--r-card`: cards, panels, consoles, disclosures), and `999 px` (`--r-pill`: compact status pills, chips, theme toggle, language selector).
- **Responsive floor:** layouts are mobile-first and tested down to `320 px` viewport width across Latin, long-word (German, Finnish), RTL (Arabic) and CJK (Japanese) pages with zero horizontal scroll (`scrollWidth <= innerWidth`).
