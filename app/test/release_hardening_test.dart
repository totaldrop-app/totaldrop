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
  QrGrid crateApiTransferQrForCode({required String code}) =>
      QrGrid(modules: '${'10' * 220}1', width: 21);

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

  testWidgets(
    'SendView confirmed Stop aborts even if peer accepts during dialog (#769)',
    (tester) async {
      final repo = FakeRepository();
      final vm = SendViewModel(repository: repo, fileSource: FakeFileSource())
        ..addFakeFileForTest('secret.pdf');

      await tester.pumpWidget(_app(SendView(viewModel: vm)));
      final l = await AppLocalizations.delegate.load(const Locale('en'));

      unawaited(vm.start());
      repo.prepared.complete(FakeSession());
      await tester.pump();
      repo.events.add(
        const TransferEvent(
          kind: EventKind.connected,
          words: ['alpha', 'bravo', 'charlie'],
          done: 0,
          total: 0,
          summary: null,
          error: null,
        ),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(vm.stage, SendStage.connected);

      await tester.scrollUntilVisible(
        find.widgetWithText(OutlinedButton, l.stop),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.pump();
      await tester.tap(find.widgetWithText(OutlinedButton, l.stop));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text(l.cancelTransferTitle), findsOneWidget);

      // While the confirmation dialog is open, the peer accepts and progress
      // transitions SendStage.connected -> SendStage.transferring.
      repo.events.add(
        const TransferEvent(
          kind: EventKind.progress,
          words: [],
          done: 1024,
          total: 4096,
          summary: null,
          error: null,
        ),
      );
      await tester.pump();
      expect(vm.stage, SendStage.transferring);

      // Confirming Stop MUST still abort the transfer.
      await tester.tap(find.widgetWithText(FilledButton, l.stop));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));

      expect(vm.stage, SendStage.picking);
      expect(repo.stoppers.single.stopped, isTrue);
    },
  );

  testWidgets(
    'ReceiveView PopScope decline does not pop a route pushed on top during await (#769)',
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

      // Trigger PopScope decline, then push another route while decline is in flight.
      unawaited(nav.maybePop());
      await tester.pump();
      expect(vm.stage, ReceiveStage.declined);

      unawaited(
        nav.push(
          MaterialPageRoute<void>(
            builder: (_) => const Scaffold(body: Text('OverlayScreen')),
          ),
        ),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text('OverlayScreen'), findsOneWidget);

      // Completing decline must NOT pop OverlayScreen.
      repo.declining!.complete();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text('OverlayScreen'), findsOneWidget);
    },
  );

  test('SendViewModel notification stop during prepareSend disposes late session cleanly (#769)', () async {
    final repo = FakeRepository();
    final keep = FakeKeepAlive();
    final vm = SendViewModel(repository: repo, keepAlive: keep)
      ..addFakeFileForTest('notes.txt');

    unawaited(vm.start());
    expect(vm.stage, SendStage.preparing);
    expect(keep.onStop, isNotNull);

    // Simulate notification Stop before prepareSend resolves.
    keep.onStop!();
    expect(vm.stage, SendStage.picking);
    expect(repo.stoppers.single.stopped, isTrue);

    final late = FakeSession();
    repo.prepared.complete(late);
    await pumpEventQueue();

    expect(late.disposed, isTrue);
    expect(vm.stage, SendStage.picking);
    expect(vm.code, isNull);
  });

  test('SendViewModel.start guards against cancel() racing prepareSend completion (#769)', () async {
    final repo = FakeRepository();
    final keep = FakeKeepAlive();
    final vm = SendViewModel(repository: repo, keepAlive: keep)
      ..addFakeFileForTest('notes.txt');

    unawaited(vm.start());
    expect(vm.stage, SendStage.preparing);

    // Direct cancel() clears _stopper without incrementing _generation.
    vm.cancel();
    expect(repo.stoppers.single.stopped, isTrue);

    final late = FakeSession();
    repo.prepared.complete(late);
    await pumpEventQueue();

    expect(late.disposed, isTrue);
    expect(vm.stage, SendStage.picking);
    expect(vm.code, isNull);
  });
}
