// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// TotalDrop's brand colours. The app follows the system's colours when the
/// system offers them (Material You on Android 12+); the Aurora palette below
/// is the fallback UI scheme, while the Beam Drop mark keeps its Monochrome
/// Ink colours in every theme (ADR 0030).
abstract final class Brand {
  static const markLight = Color(0xFF14161D);
  static const markDark = Color(0xFFF2F4F8);
  static const markOnLight = Color(0xFFFFFFFF);
  static const markOnDark = Color(0xFF14161D);

  static const paper = Color(0xFFF4F2FB);
  static const ink = Color(0xFF22184F);
  static const accent = Color(0xFF6D4AE0);
  static const night = Color(0xFF140E33);
  static const glow = Color(0xFFA68BFF);
  static const mist = Color(0xFFE2DCF6);
  static const muted = Color(0xFF463D72);
  static const night2 = Color(0xFF1E1648);
  static const glowMuted = Color(0xFFB9B1E0);
  static const ruleDark = Color(0xFF2E2566);
}

const _display = 'BricolageGrotesque';
const _body = 'AtkinsonHyperlegible';

/// Transparent edge-to-edge system bars with icon brightness matching
/// [brightness], for both screens with an AppBar and screens without one.
SystemUiOverlayStyle systemOverlayStyleFor(Brightness brightness) {
  final iconBrightness = brightness == Brightness.light
      ? Brightness.dark
      : Brightness.light;
  return SystemUiOverlayStyle(
    statusBarColor: Colors.transparent,
    statusBarIconBrightness: iconBrightness,
    statusBarBrightness: brightness,
    systemStatusBarContrastEnforced: false,
    systemNavigationBarColor: Colors.transparent,
    systemNavigationBarDividerColor: Colors.transparent,
    systemNavigationBarIconBrightness: iconBrightness,
  );
}

/// The Aurora palette as a Material scheme, for when the system offers no
/// colours of its own. Values are the design system's tokens: `bg`,
/// `bg-raised`, `rule`, `outline`, `ink`, `ink-muted`, `accent`, `on-accent`.
ColorScheme fallbackScheme(Brightness brightness) {
  final base = ColorScheme.fromSeed(
    seedColor: Brand.accent,
    brightness: brightness,
  );
  return brightness == Brightness.light
      ? base.copyWith(
          primary: Brand.accent,
          onPrimary: const Color(0xFFFFFFFF),
          surface: Brand.paper,
          onSurface: Brand.ink,
          onSurfaceVariant: Brand.muted,
          surfaceContainerLowest: Brand.paper,
          surfaceContainerLow: Brand.paper,
          surfaceContainer: Brand.mist,
          surfaceContainerHigh: Brand.mist,
          surfaceContainerHighest: Brand.mist,
          secondaryContainer: Brand.mist,
          onSecondaryContainer: Brand.ink,
          outline: Brand.muted,
          outlineVariant: Brand.mist,
        )
      : base.copyWith(
          primary: Brand.glow,
          onPrimary: Brand.night,
          surface: Brand.night,
          onSurface: Brand.paper,
          onSurfaceVariant: Brand.glowMuted,
          surfaceContainerLowest: Brand.night,
          surfaceContainerLow: Brand.night,
          surfaceContainer: Brand.night2,
          surfaceContainerHigh: Brand.night2,
          surfaceContainerHighest: Brand.night2,
          secondaryContainer: Brand.night2,
          onSecondaryContainer: Brand.paper,
          outline: Brand.glowMuted,
          outlineVariant: Brand.ruleDark,
        );
}

TextTheme _text(TextTheme base) {
  // Display type is tracked tight only where it is large; titles keep air.
  TextStyle? display(TextStyle? s, FontWeight w, double tracking) =>
      s?.copyWith(
        fontFamily: _display,
        fontWeight: w,
        letterSpacing: tracking,
        height: 1.12,
        fontVariations: [FontVariation('wght', w.value.toDouble())],
      );
  // Atkinson Hyperlegible is already wide: drop Material's extra tracking.
  TextStyle? body(TextStyle? s, [FontWeight? w]) =>
      s?.copyWith(letterSpacing: 0.1, fontWeight: w);
  final t = base.apply(fontFamily: _body);
  return t.copyWith(
    displayLarge: display(t.displayLarge, FontWeight.w800, -1.0),
    displayMedium: display(t.displayMedium, FontWeight.w800, -0.8),
    displaySmall: display(t.displaySmall, FontWeight.w800, -0.6),
    headlineLarge: display(t.headlineLarge, FontWeight.w800, -0.4),
    headlineMedium: display(t.headlineMedium, FontWeight.w700, -0.2),
    headlineSmall: display(t.headlineSmall, FontWeight.w700, 0),
    titleLarge: display(t.titleLarge, FontWeight.w700, 0),
    titleMedium: body(t.titleMedium, FontWeight.w700),
    titleSmall: body(t.titleSmall, FontWeight.w700),
    bodyLarge: body(t.bodyLarge),
    bodyMedium: body(t.bodyMedium),
    bodySmall: body(t.bodySmall),
    labelLarge: body(t.labelLarge, FontWeight.w700),
  );
}

/// Rams: surfaces are told apart by colour and a hairline, never by shadow.
/// Every elevation is 0 and no surface takes the primary tint.
ThemeData buildTheme(ColorScheme scheme) {
  final base = ThemeData(colorScheme: scheme, useMaterial3: true);
  final overlayStyle = systemOverlayStyleFor(scheme.brightness);
  return base.copyWith(
    textTheme: _text(base.textTheme),
    scaffoldBackgroundColor: scheme.surface,
    pageTransitionsTheme: const PageTransitionsTheme(
      builders: {
        TargetPlatform.android: PredictiveBackPageTransitionsBuilder(),
      },
    ),
    appBarTheme: AppBarTheme(
      centerTitle: false,
      elevation: 0,
      scrolledUnderElevation: 0,
      backgroundColor: scheme.surface,
      surfaceTintColor: Colors.transparent,
      systemOverlayStyle: overlayStyle,
    ),
    cardTheme: const CardThemeData(
      elevation: 0,
      margin: EdgeInsets.zero,
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.all(Radius.circular(28)),
      ),
    ),
    dialogTheme: DialogThemeData(
      elevation: 0,
      backgroundColor: scheme.surface,
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.all(Radius.circular(28)),
        side: BorderSide(color: scheme.outlineVariant),
      ),
    ),
    snackBarTheme: SnackBarThemeData(
      elevation: 0,
      behavior: SnackBarBehavior.floating,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.all(Radius.circular(16)),
      ),
      backgroundColor: scheme.onSurface,
      contentTextStyle: TextStyle(
        fontFamily: _body,
        color: scheme.surface,
        fontSize: 14,
      ),
    ),
    dividerTheme: DividerThemeData(
      color: scheme.outlineVariant,
      thickness: 1,
      space: 1,
    ),
    listTileTheme: const ListTileThemeData(contentPadding: EdgeInsets.zero),
    progressIndicatorTheme: ProgressIndicatorThemeData(
      color: scheme.primary,
      linearTrackColor: scheme.surfaceContainerHigh,
    ),
    switchTheme: SwitchThemeData(
      trackOutlineColor: WidgetStateProperty.resolveWith(
        (states) => states.contains(WidgetState.selected)
            ? Colors.transparent
            : scheme.outline,
      ),
    ),
    filledButtonTheme: FilledButtonThemeData(
      style: FilledButton.styleFrom(
        minimumSize: const Size(64, 56),
        textStyle: const TextStyle(
          fontFamily: _body,
          fontWeight: FontWeight.w700,
          fontSize: 16,
        ),
      ),
    ),
    outlinedButtonTheme: OutlinedButtonThemeData(
      style: OutlinedButton.styleFrom(
        minimumSize: const Size(64, 56),
        side: BorderSide(color: scheme.outline),
        textStyle: const TextStyle(
          fontFamily: _body,
          fontWeight: FontWeight.w700,
          fontSize: 16,
        ),
      ),
    ),
    segmentedButtonTheme: SegmentedButtonThemeData(
      style: SegmentedButton.styleFrom(
        elevation: 0,
        surfaceTintColor: Colors.transparent,
        minimumSize: const Size(64, 48),
        side: BorderSide(color: scheme.outline),
        selectedBackgroundColor: scheme.secondaryContainer,
        selectedForegroundColor: scheme.onSecondaryContainer,
        textStyle: const TextStyle(
          fontFamily: _body,
          fontWeight: FontWeight.w700,
          fontSize: 15,
        ),
      ),
    ),
    inputDecorationTheme: InputDecorationTheme(
      border: const OutlineInputBorder(
        borderRadius: BorderRadius.all(Radius.circular(16)),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: const BorderRadius.all(Radius.circular(16)),
        borderSide: BorderSide(color: scheme.outline),
      ),
    ),
    // Material 3 Expressive, part by part as material_ui ships it (ADR
    // 0011). Icon buttons keep their Material 3 size and turn into a
    // rounded square while pressed. In a text field or a list row they
    // need KeepIconButtonVariant.
    iconButtonTheme: const IconButtonThemeData(
      variant: StyleVariant.material3Expressive,
    ),
    textButtonTheme: TextButtonThemeData(
      style: TextButton.styleFrom(
        textStyle: const TextStyle(
          fontFamily: _body,
          fontWeight: FontWeight.w700,
          fontSize: 14,
        ),
      ),
    ),
  );
}

/// Shared spacing.
abstract final class Gap {
  static const s = SizedBox(height: 8, width: 8);
  static const m = SizedBox(height: 16, width: 16);
  static const l = SizedBox(height: 24, width: 24);
  static const xl = SizedBox(height: 40, width: 40);
}

/// Lets the motion that Material 3 Expressive adds follow the system's
/// "Remove animations" setting (ADR 0011), as the mark does: an icon
/// button then changes shape at once instead of morphing. Wraps the app
/// in `MaterialApp.builder`, below the theme. While the setting is on, its
/// IconButtonTheme wins over a `Theme` lower in the tree that sets
/// `iconButtonTheme`; set icon button styles here or in [buildTheme].
class SystemMotion extends StatelessWidget {
  const SystemMotion({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    Widget content = AnnotatedRegion<SystemUiOverlayStyle>(
      value: systemOverlayStyleFor(theme.brightness),
      child: child,
    );
    if (!(MediaQuery.maybeDisableAnimationsOf(context) ?? false)) {
      return content;
    }
    final icons = IconButtonTheme.of(context);
    return IconButtonTheme(
      data: IconButtonThemeData(
        variant: icons.variant,
        style: (icons.style ?? const ButtonStyle()).copyWith(
          animationDuration: Duration.zero,
        ),
      ),
      child: content,
    );
  }
}

/// Gives an icon button the app theme's style variant back where
/// material_ui 1.8.0 drops it: InputDecorator (prefix and suffix icons)
/// and ListTile (leading and trailing) rebuild the icon button theme from
/// its style alone, so a button there falls back to plain Material 3. The
/// style those widgets set (their colours, and SystemMotion's duration) is
/// kept. Remove once material_ui keeps the variant (#259).
class KeepIconButtonVariant extends StatelessWidget {
  const KeepIconButtonVariant({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final here = IconButtonTheme.of(context);
    return IconButtonTheme(
      data: IconButtonThemeData(
        style: here.style,
        variant: here.variant ?? Theme.of(context).iconButtonTheme.variant,
      ),
      child: child,
    );
  }
}
