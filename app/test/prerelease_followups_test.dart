// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Pre-release hardening follow-ups (#757): the notification's Stop while a
// receive is still connecting, a retry outside the failed stage, a decline
// that throws something unexpected, a transfer stream that closes without a
// result, the shown-text cache, and a first-run gate whose storage fails.
import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:totaldrop/data/background_access.dart';
import 'package:totaldrop/data/settings_repository.dart';
import 'package:totaldrop/l10n/app_localizations.dart';
import 'package:totaldrop/src/rust/api/l10n.dart' show ShownText;
import 'package:totaldrop/src/rust/api/transfer.dart';
import 'package:totaldrop/src/rust/frb_generated.dart';
import 'package:totaldrop/ui/core/l10n.dart';
import 'package:totaldrop/ui/receive/receive_view_model.dart';
import 'package:totaldrop/ui/send/send_view_model.dart';
import 'package:totaldrop/ui/setup/background_reminder.dart';

import 'fakes.dart';

int _shownTextCalls = 0;

class _Rust implements RustLibApi {
  @override
  ShownText crateApiL10NShownText({required String text}) {
    _shownTextCalls++;
    return ShownText(text: text, short: false, hidden: false);
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// A repository whose receiveFolder() waits for the test.
class _SlowFolderRepo extends FakeRepository {
  final folder = Completer<String>();

  @override
  Future<String> receiveFolder() => folder.future;
}

/// A repository whose decline() throws something that is not a TransferError.
class _ThrowingDeclineRepo extends FakeRepository {
  @override
  Future<void> decline(Offer offer) async {
    declined.add(offer);
    throw StateError('platform channel gone');
  }
}

class _FailingAccess implements BackgroundAccess {
  @override
  Future<BackgroundState> state() => Future.error(StateError('no settings'));

  @override
  Future<bool> open(BackgroundPage page) async => false;
}

class _Settings extends ChangeNotifier implements SettingsRepository {
  @override
  bool backgroundSetupSeen = false;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

Future<void> _settle() => Future<void>.delayed(Duration.zero);

void main() {
  setUpAll(() => RustLib.initMock(api: _Rust()));

  group('ReceiveViewModel', () {
    test(
      'notification Stop while the folder is made returns to entry',
      () async {
        final repo = _SlowFolderRepo();
        final keep = FakeKeepAlive();
        final vm = ReceiveViewModel(repository: repo, keepAlive: keep);
        vm.setInput('7-harbor-rocket');

        final connecting = vm.connect();
        final offer = FakeOffer();
        repo.connected.complete(offer);
        await _settle();
        expect(vm.stage, ReceiveStage.connecting);
        expect(keep.active, isTrue);

        keep.onStop!();
        expect(vm.stage, ReceiveStage.entering);
        expect(repo.stoppers.single.stopped, isTrue);
        expect(keep.active, isFalse);

        repo.folder.complete('/tmp/TotalDrop');
        await connecting;

        // The late offer is declined, not reopened on a dead stopper.
        expect(vm.stage, ReceiveStage.entering);
        expect(vm.offer, isNull);
        expect(repo.declined, [same(offer)]);
      },
    );

    test('retry does nothing outside the failed stage', () async {
      final repo = FakeRepository();
      final vm = ReceiveViewModel(repository: repo);
      vm.setInput('7-harbor-rocket');
      unawaited(vm.connect());
      expect(vm.stage, ReceiveStage.connecting);

      vm.retry();
      expect(vm.stage, ReceiveStage.connecting);
      expect(vm.input, '7-harbor-rocket');
      expect(vm.connectingCode, '7-harbor-rocket');
    });

    test('decline swallows an error that is not from the core', () async {
      final repo = _ThrowingDeclineRepo();
      final vm = ReceiveViewModel(repository: repo);
      vm.setInput('7-harbor-rocket');
      final connecting = vm.connect();
      repo.connected.complete(FakeOffer());
      await connecting;
      expect(vm.stage, ReceiveStage.offered);

      await vm.decline();
      expect(vm.stage, ReceiveStage.declined);
      expect(repo.declined, hasLength(1));
    });

    test('a stream that closes without a result fails the receive', () async {
      final repo = FakeRepository();
      final keep = FakeKeepAlive();
      final vm = ReceiveViewModel(repository: repo, keepAlive: keep);
      vm.setInput('7-harbor-rocket');
      final connecting = vm.connect();
      repo.connected.complete(FakeOffer());
      await connecting;
      await vm.accept();
      expect(vm.stage, ReceiveStage.transferring);

      await repo.events.close();
      await _settle();

      expect(vm.stage, ReceiveStage.failed);
      expect(vm.error?.kind, ErrorKind.other);
      expect(keep.active, isFalse);
    });

    test('a stream closing after the result does not fail it', () async {
      final repo = FakeRepository();
      final vm = ReceiveViewModel(repository: repo);
      vm.setInput('7-harbor-rocket');
      final connecting = vm.connect();
      repo.connected.complete(FakeOffer());
      await connecting;
      await vm.accept();

      repo.events.add(
        TransferEvent(
          kind: EventKind.finished,
          words: const [],
          done: 0,
          total: 0,
          summary: const TransferSummary(
            filesOk: 1,
            filesFailed: 0,
            bytes: 1,
            saved: [],
          ),
          error: null,
        ),
      );
      await repo.events.close();
      await _settle();

      expect(vm.stage, ReceiveStage.done);
    });

    test('reset starts a new session id', () {
      final vm = ReceiveViewModel(repository: FakeRepository());
      final before = vm.sessionId;
      vm.reset();
      expect(vm.sessionId, isNot(before));
    });
  });

  group('SendViewModel', () {
    test('a stream that closes without a result fails the send', () async {
      final repo = FakeRepository();
      final keep = FakeKeepAlive();
      final vm = SendViewModel(repository: repo, keepAlive: keep)
        ..addFakeFileForTest('a.txt');

      final starting = vm.start();
      repo.prepared.complete(FakeSession());
      await starting;
      expect(vm.busy, isTrue);

      await repo.events.close();
      await _settle();

      expect(vm.stage, SendStage.failed);
      expect(vm.error?.kind, ErrorKind.other);
      expect(keep.active, isFalse);
    });

    test('reset starts a new session id', () {
      final vm = SendViewModel(repository: FakeRepository());
      final before = vm.sessionId;
      vm.reset();
      expect(vm.sessionId, isNot(before));
    });
  });

  test('clearShownTextCache makes the next call ask the core again', () {
    _shownTextCalls = 0;
    final text = StringBuffer('a secret').toString();
    shownText(text);
    shownText(text);
    expect(_shownTextCalls, 1);

    clearShownTextCache();
    shownText(text);
    expect(_shownTextCalls, 2);
  });

  testWidgets('FirstRunGate shows the app when reading the state fails', (
    tester,
  ) async {
    final prompts = BackgroundPrompts(
      settings: _Settings(),
      access: _FailingAccess(),
    );
    await tester.pumpWidget(
      MaterialApp(
        locale: const Locale('en'),
        localizationsDelegates: const [
          AppLocalizations.delegate,
          ...GlobalMaterialLocalizations.delegates,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
        home: FirstRunGate(prompts: prompts, child: const Text('home')),
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(find.text('home'), findsOneWidget);
  });
}
