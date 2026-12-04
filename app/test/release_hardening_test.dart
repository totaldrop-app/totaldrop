// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Pre-release Android hardening tests (#757): Receive connect double-tap
// guard, PopScope post-await decline reset guard, Paste post-await mounted
// guard, and SendView picked-filename control/Bidi sanitization.
import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:totaldrop/l10n/app_localizations.dart';
import 'package:totaldrop/src/rust/api/l10n.dart' show ShownText;
import 'package:totaldrop/src/rust/api/transfer.dart';
import 'package:totaldrop/src/rust/frb_generated.dart';
import 'package:totaldrop/ui/core/theme.dart';
import 'package:totaldrop/ui/receive/receive_view.dart';
import 'package:totaldrop/ui/receive/receive_view_model.dart';
import 'package:totaldrop/ui/send/send_view.dart';
import 'package:totaldrop/ui/send/send_view_model.dart';

import 'fakes.dart';

class _CountingConnectRepo extends FakeRepository {
  int connectCalls = 0;

  @override
  Future<Offer> connect(String code, Stopper stopper) {
    connectCalls++;
    return super.connect(code, stopper);
  }
}

class _Rust implements RustLibApi {
  @override
  String crateApiL10NRevealControls({required String name}) =>
      name.replaceAll('\u202E', '[U+202E]');

  @override
  bool crateApiL10NNeedsEnglish({required String tag, required String key}) =>
      false;

  @override
  ShownText crateApiL10NShownText({required String text}) =>
      ShownText(text: text, short: false, hidden: text.contains('\u202E'));

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

Widget _app(Widget home) => MaterialApp(
  theme: buildTheme(fallbackScheme(Brightness.light)),
  locale: const Locale('en'),
  localizationsDelegates: const [
    AppLocalizations.delegate,
    ...GlobalMaterialLocalizations.delegates,
  ],
  supportedLocales: AppLocalizations.supportedLocales,
  builder: (context, child) => SystemMotion(child: child!),
  home: home,
);

void main() {
  setUpAll(() => RustLib.initMock(api: _Rust()));

  test(
    'ReceiveViewModel.connect ignores a second call while already connecting',
    () async {
      final repo = _CountingConnectRepo();
      final vm = ReceiveViewModel(repository: repo);
      vm.setInput('7-harbor-rocket');

      final first = vm.connect();
      final second = vm.connect();
      await second;

      expect(repo.connectCalls, 1);
      expect(repo.stoppers, hasLength(1));
      expect(vm.stage, ReceiveStage.connecting);

      final offer = FakeOffer();
      repo.connected.complete(offer);
      await first;

      expect(vm.stage, ReceiveStage.offered);
      expect(vm.offer, same(offer));
      expect(repo.declined, isEmpty);
    },
  );

  testWidgets(
    'ReceiveView PopScope decline does not reset a newly started session',
    (tester) async {
      final repo = FakeRepository();
      final vm = ReceiveViewModel(repository: repo);
      vm.setInput('7-harbor-rocket');
      unawaited(vm.connect());
      repo.connected.complete(FakeOffer());
      await tester.pump();
      expect(vm.stage, ReceiveStage.offered);

      repo.declining = Completer<void>();

      late NavigatorState nav;
      await tester.pumpWidget(
        _app(
          Builder(
            builder: (context) {
              nav = Navigator.of(context);
              return const Scaffold(body: Text('Home'));
            },
          ),
        ),
      );

      unawaited(
        nav.push(
          MaterialPageRoute<void>(builder: (_) => ReceiveView(viewModel: vm)),
        ),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.byType(ReceiveView), findsOneWidget);

      // Back from an offered transfer triggers PopScope -> await vm.decline().
      unawaited(nav.maybePop());
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(vm.stage, ReceiveStage.declined);

      // User taps Done while _repo.decline() is still in flight, then starts
      // a fresh Receive session on the singleton ViewModel.
      await tester.tap(find.text('Done'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text('Home'), findsOneWidget);

      repo.connected = Completer<Offer>();
      vm.setInput('9-coral-comet');
      unawaited(vm.connect());
      unawaited(
        nav.push(
          MaterialPageRoute<void>(builder: (_) => ReceiveView(viewModel: vm)),
        ),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(vm.stage, ReceiveStage.connecting);

      // Completing the earlier decline must NOT wipe or pop the new session.
      repo.declining!.complete();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));

      expect(vm.stage, ReceiveStage.connecting);
      expect(vm.connectingCode, '9-coral-comet');
      expect(find.byType(ReceiveView), findsOneWidget);
    },
  );

  testWidgets('ReceiveView Paste ignores clipboard data arriving after pop', (
    tester,
  ) async {
    final clipboardPending = Completer<Map<String, dynamic>>();
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(SystemChannels.platform, (call) async {
          if (call.method == 'Clipboard.getData') {
            return clipboardPending.future;
          }
          return null;
        });
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, null);
    });

    final vm = ReceiveViewModel(repository: FakeRepository());
    late NavigatorState nav;
    await tester.pumpWidget(
      _app(
        Builder(
          builder: (context) {
            nav = Navigator.of(context);
            return const Scaffold(body: Text('Home'));
          },
        ),
      ),
    );

    unawaited(
      nav.push(
        MaterialPageRoute<void>(builder: (_) => ReceiveView(viewModel: vm)),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));

    await tester.tap(find.byTooltip('Paste'));
    await tester.pump();

    // Pop ReceiveView before Clipboard.getData resolves so its controller is
    // disposed before the clipboard future completes.
    nav.pop();
    await tester.pumpAndSettle();
    expect(find.byType(ReceiveView), findsNothing);

    clipboardPending.complete({'text': '7-harbor-rocket'});
    await tester.pump();

    expect(tester.takeException(), isNull);
    expect(vm.input, isEmpty);
  });

  testWidgets(
    'SendView passes picked filenames through revealControls to block RLO spoofing',
    (tester) async {
      final vm = SendViewModel(repository: FakeRepository())
        ..addFakeFileForTest('invoice\u202Egpj.exe');

      await tester.pumpWidget(_app(SendView(viewModel: vm)));
      await tester.pump();

      expect(find.text('invoice[U+202E]gpj.exe'), findsOneWidget);
      expect(find.text('invoice\u202Egpj.exe'), findsNothing);
    },
  );
}
