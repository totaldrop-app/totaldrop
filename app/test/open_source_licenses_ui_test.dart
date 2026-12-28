// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Widget tests for the localized Open-source licenses entry in SettingsView
// and the scoped LicensePage padding, contrast, RTL, and empty-version rules
// (#1010).

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:totaldrop/data/settings_repository.dart';
import 'package:totaldrop/l10n/app_localizations.dart';
import 'package:totaldrop/src/rust/frb_generated.dart';
import 'package:totaldrop/ui/core/theme.dart';
import 'package:totaldrop/ui/settings/settings_view.dart';

class _Rust implements RustLibApi {
  @override
  bool crateApiL10NHasDraftTranslation({required String tag}) => false;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _StubSettings extends ChangeNotifier implements SettingsRepository {
  @override
  String get defaultServer => 'wss://rendezvous.totaldrop.app';

  @override
  String server = 'wss://rendezvous.totaldrop.app';

  @override
  bool privacyMode = false;

  @override
  Future<void> setServer(String value) async {
    server = value.trim();
    notifyListeners();
  }

  @override
  Future<void> resetServer() async {
    server = defaultServer;
    notifyListeners();
  }

  @override
  Future<void> setPrivacyMode(bool value) async {
    privacyMode = value;
    notifyListeners();
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

Widget _app({
  Key? key,
  required Locale locale,
  required Widget child,
  Brightness brightness = Brightness.light,
}) {
  return MaterialApp(
    key: key,
    theme: buildTheme(fallbackScheme(brightness)),
    locale: locale,
    supportedLocales: AppLocalizations.supportedLocales,
    localizationsDelegates: const [
      AppLocalizations.delegate,
      ...GlobalMaterialLocalizations.delegates,
    ],
    builder: (context, inner) => SystemMotion(child: inner!),
    home: child,
  );
}

void main() {
  setUpAll(() {
    RustLib.initMock(api: _Rust());
    LicenseRegistry.addLicense(() async* {
      yield const LicenseEntryWithLineBreaks(<String>[
        '__totaldrop_test_pkg__',
      ], 'Sample SIL OFL 1.1 test license notice.');
    });
  });

  testWidgets(
    'SettingsView opens scoped LicensePage with padding and opens entries',
    (tester) async {
      final settings = _StubSettings();
      addTearDown(settings.dispose);

      await tester.pumpWidget(
        _app(
          locale: const Locale('en'),
          child: SettingsView(settings: settings, version: '0.4.0-beta.1'),
        ),
      );
      await tester.pumpAndSettle();
      final l = await AppLocalizations.delegate.load(const Locale('en'));

      await tester.scrollUntilVisible(
        find.text(l.settingsLicenses),
        120,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.ensureVisible(find.text(l.settingsLicenses));
      await tester.pumpAndSettle();
      await tester.tap(find.text(l.settingsLicenses));
      await tester.pumpAndSettle();

      expect(find.byType(LicensePage), findsOneWidget);
      expect(find.text('TotalDrop'), findsOneWidget);
      expect(find.text('\u20680.4.0-beta.1\u2069'), findsOneWidget);

      final ctx = tester.element(find.byType(LicensePage));
      final scoped = Theme.of(ctx);
      expect(
        scoped.listTileTheme.contentPadding,
        const EdgeInsetsDirectional.only(start: 16, end: 24),
      );
      expect(scoped.highlightColor.a, closeTo(0.08, 0.005));

      final pkg = find.text('__totaldrop_test_pkg__');
      await tester.scrollUntilVisible(
        pkg,
        120,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.ensureVisible(pkg);
      await tester.pumpAndSettle();
      await tester.tap(pkg);
      await tester.pumpAndSettle();

      expect(
        find.text('Sample SIL OFL 1.1 test license notice.'),
        findsOneWidget,
      );
    },
  );

  testWidgets(
    'empty version omits isolate marks and wide dark LicensePage keeps contrast',
    (tester) async {
      final settings = _StubSettings();
      addTearDown(settings.dispose);
      tester.view.physicalSize = const Size(840, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        _app(
          locale: const Locale('en'),
          brightness: Brightness.dark,
          child: SettingsView(settings: settings, version: ''),
        ),
      );
      await tester.pumpAndSettle();
      final l = await AppLocalizations.delegate.load(const Locale('en'));

      await tester.scrollUntilVisible(
        find.text(l.settingsLicenses),
        120,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.ensureVisible(find.text(l.settingsLicenses));
      await tester.pumpAndSettle();
      await tester.tap(find.text(l.settingsLicenses));
      await tester.pumpAndSettle();

      expect(find.byType(LicensePage), findsOneWidget);
      expect(find.text('\u2068\u2069'), findsNothing);
      final ctx = tester.element(find.byType(LicensePage));
      expect(Theme.of(ctx).highlightColor.a, closeTo(0.12, 0.005));
    },
  );

  testWidgets(
    'open LicensePage updates theme dynamically when brightness changes',
    (tester) async {
      final settings = _StubSettings();
      addTearDown(settings.dispose);
      final brightness = ValueNotifier<Brightness>(Brightness.light);
      addTearDown(brightness.dispose);

      await tester.pumpWidget(
        ValueListenableBuilder<Brightness>(
          valueListenable: brightness,
          builder: (context, mode, _) => _app(
            locale: const Locale('en'),
            brightness: mode,
            child: SettingsView(settings: settings, version: '0.4.0-beta.1'),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final l = await AppLocalizations.delegate.load(const Locale('en'));

      await tester.scrollUntilVisible(
        find.text(l.settingsLicenses),
        120,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.ensureVisible(find.text(l.settingsLicenses));
      await tester.pumpAndSettle();
      await tester.tap(find.text(l.settingsLicenses));
      await tester.pumpAndSettle();

      var ctx = tester.element(find.byType(LicensePage));
      expect(Theme.of(ctx).brightness, Brightness.light);
      expect(Theme.of(ctx).highlightColor.a, closeTo(0.08, 0.005));
      expect(
        Theme.of(ctx).listTileTheme.contentPadding,
        const EdgeInsetsDirectional.only(start: 16, end: 24),
      );

      brightness.value = Brightness.dark;
      await tester.pumpAndSettle();

      ctx = tester.element(find.byType(LicensePage));
      expect(Theme.of(ctx).brightness, Brightness.dark);
      expect(Theme.of(ctx).highlightColor.a, closeTo(0.12, 0.005));
      expect(
        Theme.of(ctx).listTileTheme.contentPadding,
        const EdgeInsetsDirectional.only(start: 16, end: 24),
      );
    },
  );

  testWidgets(
    'SettingsView renders localized button in tr and RTL locales and opens page',
    (tester) async {
      final locales = [
        const Locale('tr'),
        const Locale('ar'),
        const Locale('fa'),
        const Locale('he'),
        const Locale('ur'),
      ];
      for (final locale in locales) {
        final settings = _StubSettings();
        addTearDown(settings.dispose);

        await tester.pumpWidget(
          _app(
            key: ValueKey('app-${locale.toLanguageTag()}'),
            locale: locale,
            child: SettingsView(
              key: ValueKey(locale.toLanguageTag()),
              settings: settings,
              version: '0.4.0-beta.1',
            ),
          ),
        );
        await tester.pumpAndSettle();
        final l = await AppLocalizations.delegate.load(locale);

        if (locale.languageCode != 'tr') {
          final dir = Directionality.of(
            tester.element(find.byType(SettingsView)),
          );
          expect(dir, TextDirection.rtl, reason: locale.toLanguageTag());
        }

        await tester.scrollUntilVisible(
          find.text(l.settingsLicenses),
          120,
          scrollable: find.byType(Scrollable).first,
        );
        await tester.ensureVisible(find.text(l.settingsLicenses));
        await tester.pumpAndSettle();
        expect(find.text(l.settingsLicenses), findsOneWidget);
        expect(l.settingsLicenses, isNot('Open-source licenses'));

        await tester.tap(find.text(l.settingsLicenses));
        await tester.pumpAndSettle();
        expect(find.byType(LicensePage), findsOneWidget);
      }
    },
  );

  test(
    'all non-English locales have localized non-empty settingsLicenses',
    () async {
      final en = await AppLocalizations.delegate.load(const Locale('en'));
      for (final locale in AppLocalizations.supportedLocales) {
        final l = await AppLocalizations.delegate.load(locale);
        expect(
          l.settingsLicenses.trim(),
          isNotEmpty,
          reason: 'Missing settingsLicenses for ${locale.toLanguageTag()}',
        );
        if (locale.languageCode != 'en') {
          expect(
            l.settingsLicenses,
            isNot(en.settingsLicenses),
            reason:
                'Untranslated settingsLicenses for ${locale.toLanguageTag()}',
          );
        }
      }
    },
  );
}
