---
name: windows-app-engineering
description: "Use when working on TotalDrop for Windows (a future windows/ folder): WinUI 3 and C# on the core's C ABI, Fluent design, Explorer and share integration, MSIX packaging and the Microsoft Store."
---

# Windows (TotalDrop)

Apply `software-engineering-discipline` for process. The plan is decision 0016
(`docs/decisions/0016-windows-microsoft-store.md`): WinUI 3 (Windows App SDK)
in C# with Native AOT, bound to the Rust core through a C ABI; shipped only
as an MSIX through the Microsoft Store, which signs it; winget installs the
same package from the `msstore` source. No other Windows download exists
unless a new decision adds one.

## Design

- Windows 11 (x86-64 & ARM64, all editions) Fluent 2 from Windows App SDK
  1.8 (`WindowsAppSDKSelfContained=false`): system accent (`UISettings`),
  `AdvancedEffectsEnabled`, light, dark and high contrast
  (`AccessibilitySettings.HighContrast`, `ThemeSettings`), Segoe UI
  Variable, `Segoe Fluent Icons` (`SymbolThemeFontFamily`), `MicaBackdrop`
  with `DesktopAcrylicBackdrop` and solid Fluent 2 fallback, and
  `AppWindowTitleBar` tall custom title bar with dynamic LTR/RTL DPI insets
  and neutral Fluent 2 caption buttons. The theme follows the system live
  (`docs/design.md`, section 1). Only the mark keeps its own colours and
  motion.
- Use Fluent 2 system surface brush keys rather than hardcoded hex colors:
  `CardBackgroundFillColorDefaultBrush`, `CardStrokeColorDefaultBrush`, and
  `SolidBackgroundFillColorBaseBrush`.
- Keyboard first; text scaling up to 225 %; per-monitor DPI.
- Native AOT: XAML written for trimming (`x:Bind`, no reflection
  `{Binding}`).

## Integration

- Explorer context menu "Send with TotalDrop" through `IExplorerCommand`
  with package identity: a small COM server inside `explorer.exe`, written
  in Rust (`windows` crate), not C#; it only passes the selected paths to
  the app and gets its own security review, because a bug crashes Explorer.
  Embed dual-theme File Explorer context-menu icon resource IDs `101`
  (light theme) and `102` (dark theme), selected from
  `AppsUseLightTheme`.
- Share target and share source (`DataTransferManager`); toast
  notifications with actions.
- Start at login only by user choice; single instance with activation
  forwarding.

## Security, tests and release

- No admin rights at install or run; secrets in DPAPI or Credential Manager.
- Unit tests for logic and UI automation for the main flows and the shell
  entry points, x64 and ARM64, in CI.
- Screenshots in light, dark and high contrast, 100 % and 200 % scaling, LTR
  and RTL in the PR. Store listing and release notes in every supported
  language; the agent never handles the maintainer's Partner Center
  password.
