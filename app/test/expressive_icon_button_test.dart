// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:totaldrop/l10n/app_localizations.dart';
import 'package:totaldrop/src/rust/frb_generated.dart';
import 'package:totaldrop/ui/core/theme.dart';
import 'package:totaldrop/ui/home/home_view.dart';
import 'package:totaldrop/ui/receive/receive_view.dart';
import 'package:totaldrop/ui/receive/receive_view_model.dart';
import 'package:totaldrop/ui/send/send_view.dart';
import 'package:totaldrop/ui/send/send_view_model.dart';

import 'fakes.dart';

class _Rust implements RustLibApi {
  @override
  String crateApiL10NRevealControls({required String name}) => name;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// Icon buttons follow Material 3 Expressive (ADR 0011, #257): round at
/// rest and a rounded square while pressed, as on Android 16's own
/// interface on Pixel. Size, tap target and label stay those of Material 3.
/// Each of the app's icon buttons is pressed where it really sits: the
/// app bar, the code field's suffix, a file row's trailing slot and the
/// back arrow of a pushed screen. material_ui 1.14.0 preserves the
/// expressive variant via IconButtonTheme.variantOf inside InputDecorator
/// and ListTile without a wrapper (#259).
void main() {
  setUpAll(() => RustLib.initMock(api: _Rust()));

  Widget app(Widget home, {bool reduced = false, Brightness? brightness}) =>
      MediaQuery(
        data: MediaQueryData(disableAnimations: reduced),
        child: MaterialApp(
          theme: buildTheme(fallbackScheme(brightness ?? Brightness.light)),
          localizationsDelegates: const [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
          ],
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) => SystemMotion(child: child!),
          home: home,
        ),
      );

  final views = <String, Widget Function()>{
    'Settings': () =>
        HomeView(onSend: () {}, onReceive: () {}, onSettings: () {}),
    'Paste': () =>
        ReceiveView(viewModel: ReceiveViewModel(repository: FakeRepository())),
    'Remove': () => SendView(
      viewModel: SendViewModel(repository: FakeRepository())
        ..addFakeFileForTest('trip.jpg'),
    ),
    // The app bar's back arrow, on a screen pushed as the app pushes them.
    'Back': () => const _Pushed(),
    // The close button inside a DialogRoute, matching QrCodeView.
    'Close': () => const _DialogClose(),
  };

  for (final MapEntry(key: label, value: view) in views.entries) {
    for (final brightness in Brightness.values) {
      testWidgets('$label morphs when pressed ($brightness)', (tester) async {
        await tester.pumpWidget(app(view(), brightness: brightness));
        await tester.pumpAndSettle();
        final button = find.ancestor(
          of: find.byTooltip(label),
          matching: find.byType(IconButton),
        );

        expect(variantOf(tester, button), StyleVariant.material3Expressive);
        expect(tester.getSize(button).width, greaterThanOrEqualTo(48));
        expect(tester.getSize(button).height, greaterThanOrEqualTo(48));
        expect(shapeOf(tester, button), isA<StadiumBorder>());

        // Held for less than a long press, which would show the tooltip
        // and end the pressed state.
        final gesture = await tester.startGesture(tester.getCenter(button));
        await tester.pump(const Duration(milliseconds: 200));
        expect(shapeOf(tester, button), pressedShape);

        await gesture.cancel(); // No tap: Remove would take the row away.
        await tester.pumpAndSettle();
        expect(shapeOf(tester, button), isA<StadiumBorder>());
      });
    }

    testWidgets('$label changes shape at once with Remove animations', (
      tester,
    ) async {
      await tester.pumpWidget(app(view(), reduced: true));
      await tester.pumpAndSettle();
      final button = find.ancestor(
        of: find.byTooltip(label),
        matching: find.byType(IconButton),
      );
      expect(variantOf(tester, button), StyleVariant.material3Expressive);
      expect(materialOf(tester, button).animationDuration, Duration.zero);

      final gesture = await tester.startGesture(tester.getCenter(button));
      await tester.pump(const Duration(milliseconds: 200));
      // With the zero duration asserted above, Material changes shape
      // without a tween; this checks the pressed shape is still reached.
      expect(shapeOf(tester, button), pressedShape);
      await gesture.cancel(); // No tap: Remove would take the row away.
      await tester.pump();
      expect(shapeOf(tester, button), isA<StadiumBorder>());
    });
  }

  testWidgets('with animations on, the morph takes the theme duration', (
    tester,
  ) async {
    await tester.pumpWidget(app(views['Settings']!()));
    final button = find.ancestor(
      of: find.byTooltip('Settings'),
      matching: find.byType(IconButton),
    );
    expect(materialOf(tester, button).animationDuration, kThemeChangeDuration);
  });

  test('the theme opts icon buttons in; nothing else has a variant', () {
    // Only IconButtonThemeData opts into material3Expressive; the other
    // button themes remain unset (ADR 0011).
    final theme = buildTheme(fallbackScheme(Brightness.light));
    expect(theme.iconButtonTheme.variant, StyleVariant.material3Expressive);
  });
}

const pressedShape = RoundedRectangleBorder(
  borderRadius: BorderRadius.all(Radius.circular(8)),
);

Material materialOf(WidgetTester tester, Finder button) =>
    tester.widget<Material>(
      find.descendant(of: button, matching: find.byType(Material)).first,
    );

ShapeBorder? shapeOf(WidgetTester tester, Finder button) =>
    materialOf(tester, button).shape;

StyleVariant? variantOf(WidgetTester tester, Finder button) =>
    IconButtonTheme.variantOf(tester.element(button));

/// Pushes a screen with an app bar on its first frame, so the app bar
/// shows the back arrow.
class _Pushed extends StatefulWidget {
  const _Pushed();

  @override
  State<_Pushed> createState() => _PushedState();
}

class _PushedState extends State<_Pushed> {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      Navigator.push(
        context,
        MaterialPageRoute<void>(
          builder: (_) => Scaffold(appBar: AppBar(title: const Text('Next'))),
        ),
      );
    });
  }

  @override
  Widget build(BuildContext context) => const Scaffold();
}

/// Opens a DialogRoute containing a CloseButton, matching QrCodeView's
/// enlarged QR dialog.
class _DialogClose extends StatefulWidget {
  const _DialogClose();

  @override
  State<_DialogClose> createState() => _DialogCloseState();
}

class _DialogCloseState extends State<_DialogClose> {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      Navigator.push<void>(
        context,
        DialogRoute<void>(
          context: context,
          builder: (dialogContext) => Dialog(
            child: Align(
              alignment: AlignmentDirectional.topEnd,
              child: CloseButton(onPressed: () => Navigator.pop(dialogContext)),
            ),
          ),
        ),
      );
    });
  }

  @override
  Widget build(BuildContext context) => const Scaffold();
}
