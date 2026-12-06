// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart'
    show AppLifecycleListener, AppLifecycleState, WidgetsBinding;

import '../../data/file_source.dart';
import '../../data/launch_source.dart';
import '../../data/transfer_keep_alive.dart';
import '../../data/transfer_repository.dart';
import '../../src/rust/api/transfer.dart';
import '../core/l10n.dart';

export '../../data/file_source.dart' show PickedFile;

enum SendStage {
  picking,
  preparing,
  waiting,

  /// The receiver came: compare the words while it decides. Nothing is
  /// sent until it accepts. Linux shows the same step.
  connected,
  transferring,
  done,
  failed,
}

/// What the send screen says about the text box (#326).
enum TextNotice {
  none,

  /// Send clipboard found no text on the clipboard.
  clipboardEmpty,

  /// Send clipboard found text already typed and kept it.
  clipboardKept,
}

/// The text on the clipboard, or null when it holds none.
abstract interface class TextClipboard {
  Future<String?> read();
}

/// Android 10 and later give the clipboard only to the app whose window
/// has focus. Opened from a launcher shortcut, the app's window may not
/// have it yet when its screen is up: the read waits for it, for a few
/// seconds at most (#326). Flutter reports a focused window as resumed.
class PlatformClipboard implements TextClipboard {
  const PlatformClipboard({this.focusWait = const Duration(seconds: 3)});
  final Duration focusWait;

  @override
  Future<String?> read() async {
    await _focused();
    return (await Clipboard.getData(Clipboard.kTextPlain))?.text;
  }

  Future<void> _focused() async {
    final state = WidgetsBinding.instance.lifecycleState;
    if (state == null || state == AppLifecycleState.resumed) return;
    final focused = Completer<void>();
    final listener = AppLifecycleListener(
      onResume: () {
        if (!focused.isCompleted) focused.complete();
      },
    );
    try {
      await focused.future.timeout(focusWait, onTimeout: () {});
    } finally {
      listener.dispose();
    }
  }
}

/// The most characters of a text the send screen shows in its box: one
/// very long line is slow to lay out. A longer text is shown in part and
/// sent whole (#326).
const shownTextChars = 16 * 1024;

class SendViewModel extends ChangeNotifier {
  SendViewModel({
    required TransferRepository repository,
    TransferKeepAlive keepAlive = const NoKeepAlive(),
    FileSource fileSource = const PlatformFileSource(),
    LaunchSource launches = const NoLaunches(),
    TextClipboard textClipboard = const PlatformClipboard(),
  }) : _repo = repository,
       _keeper = keepAlive,
       _source = fileSource,
       _shares = launches,
       _clipboard = textClipboard;

  final TextClipboard _clipboard;

  final LaunchSource _shares;

  final TransferRepository _repo;
  final FileSource _source;
  final TransferKeepAlive _keeper;
  bool _keptAlive = false;
  StreamSubscription<TransferEvent>? _sub;
  Stopper? _stopper;
  // Bumped by every start and reset, so a call that returns after the
  // person moved on changes nothing.
  int _generation = 0;

  /// Monotonic token for the current session, so post-await UI confirmations
  /// only act on the session that opened them (#757).
  int get sessionId => _generation;
  // Bumped by every reset only: a pick that returns after one belongs to
  // no selection.
  int _resets = 0;

  final List<PickedFile> _files = [];
  List<PickedFile> get files => List.unmodifiable(_files);
  int get totalSize => _files.fold(0, (a, f) => a + f.size);

  /// Total size of the chosen files for UIDT scheduling, or `null` when any
  /// chosen file's size could not be read (#593).
  int? get estimatedBytes =>
      _files.every((f) => f.sizeKnown) ? totalSize : null;

  bool strong = false;

  /// Sending a text instead of files (#326). The files chosen stay, for
  /// when the person goes back to them.
  bool textMode = false;

  /// The text to send, exactly as typed, pasted or shared.
  String get text => _text;
  String _text = '';
  int? _textBytes;

  /// Its size in UTF-8 bytes, which the limit counts.
  int get textBytes => _textBytes ??= utf8.encode(_text).length;
  bool get textTooLong => textBytes > maxTextBytes;
  int get maxTextBytes => _repo.maxTextBytes;

  /// The text is too long to edit in the box: only its beginning is shown,
  /// and it can only be removed.
  bool get bigText => _text.length > shownTextChars;
  TextNotice textNotice = TextNotice.none;

  /// Whether a code can be made now.
  bool get canStart =>
      textMode ? _text.isNotEmpty && !textTooLong : _files.isNotEmpty;

  SendStage stage = SendStage.picking;
  String? code;
  List<String> words = const [];
  int done = 0;
  int total = 0;
  TransferSummary? summary;
  TransferError? error;

  bool get busy =>
      stage == SendStage.preparing ||
      stage == SendStage.waiting ||
      stage == SendStage.connected ||
      stage == SendStage.transferring;

  /// Whether the picker is copying the chosen files into the app cache.
  /// For a large file that takes seconds, and the screen says so (#269).
  bool copying = false;
  bool _picking = false;

  /// Whether the last pick failed, so the screen can say so (#271).
  bool addFailed = false;

  /// Whether files shared from another app are being copied into the
  /// app's storage (#53). The screen shows the same wait as for the picker.
  bool get sharing => _pendingShares.isNotEmpty;
  // Shares taken whose copy is still being written, and shares whose files
  // were added: their copies are dropped when the selection is cleared.
  final Set<int> _pendingShares = {};
  final Set<int> _addedShares = {};

  /// Files shared from another app (#53) start copying as share [id].
  /// False while a transfer runs: then the share is not taken, and the
  /// caller says so and calls [refuseShare]. A share may come while the
  /// picker is open, or while another share copies: all their files are
  /// added.
  bool beginShare(int id) {
    if (busy) return false;
    // The last transfer's result gives way to the new selection.
    if (stage != SendStage.picking) reset();
    // Shared files are what is sent, not a text being written. The text
    // stays, for when the person goes back to it.
    _leaveTextMode();
    _pendingShares.add(id);
    addFailed = false;
    notifyListeners();
    return true;
  }

  /// Share [id] is not taken: its copy stops and is deleted.
  void refuseShare(int id) => unawaited(_shares.drop([id]));

  /// The files of share [id], copied. False, and the copy is deleted, unless
  /// [beginShare] took the share and no reset came since.
  bool addShared(int id, List<PickedFile> files) {
    if (!_pendingShares.remove(id)) {
      refuseShare(id);
      return false;
    }
    _addedShares.add(id);
    _leaveTextMode();
    for (final f in files) {
      if (_files.any((e) => e.path == f.path)) continue;
      _files.add(f);
    }
    notifyListeners();
    return true;
  }

  /// The person stopped waiting for the shares being copied: they stop
  /// and their copies are deleted. What was chosen before stays.
  void cancelShares() {
    if (_pendingShares.isEmpty) return;
    unawaited(_shares.drop(_pendingShares.toList()));
    _pendingShares.clear();
    notifyListeners();
  }

  /// The files of share [id] could not be copied: the screen says so as it
  /// does for the picker (#271).
  void shareFailed(int id) {
    if (!_pendingShares.remove(id)) return;
    addFailed = true;
    notifyListeners();
  }

  Future<void> addFiles() async {
    // One picker at a time: the plugin refuses a second one anyway. Not
    // while a share copies either.
    if (_disposed || _picking || sharing) return;
    _picking = true;
    final resets = _resets;
    if (addFailed) {
      addFailed = false;
      notifyListeners();
    }
    try {
      final picked = await _source.pick(
        onCopying: (c) {
          if (_disposed || copying == c) return;
          copying = c;
          notifyListeners();
        },
      );
      if (resets != _resets) {
        // The selection was cleared while the picker copied: these copies
        // belong to no selection, and the reset's clean-up may have missed
        // them. Nothing else is in the cache after a reset.
        unawaited(_source.clearCopies());
        return;
      }
      for (final f in picked) {
        if (_files.any((e) => e.path == f.path)) continue;
        _files.add(f);
      }
    } on Exception catch (e) {
      // The picker could not hand the files over: a path it cannot read,
      // too little memory, or no space left for its copy. The screen
      // says so; a pick that returns after a reset belongs to no
      // selection and says nothing (#271). A copy cut short by a full
      // disk may leave a partial file in the cache; clearing it here
      // would also delete the files already chosen, so a reset does it.
      debugPrint('file picker failed: $e');
      if (resets == _resets) addFailed = true;
    } finally {
      // The plugin says the copy ended just before it returns, but only
      // while someone listens; end it here too.
      if (!_disposed) {
        _picking = false;
        copying = false;
        notifyListeners();
      }
    }
  }

  @visibleForTesting
  void addFakeFileForTest(String name, {int size = 1, bool sizeKnown = true}) {
    _files.add(
      PickedFile(
        name: name,
        path: '/tmp/$name',
        size: size,
        sizeKnown: sizeKnown,
      ),
    );
  }

  void remove(PickedFile f) {
    _files.remove(f);
    // The message was about the selection as it was.
    addFailed = false;
    notifyListeners();
  }

  void setTextMode(bool on) {
    if (busy || textMode == on) return;
    textMode = on;
    textNotice = TextNotice.none;
    notifyListeners();
  }

  void _leaveTextMode() {
    textMode = false;
    textNotice = TextNotice.none;
  }

  /// The person left the send screen while choosing: a text being written
  /// goes with it, so that nothing comes back hidden in it later. Files
  /// chosen stay, as they did before texts.
  void leaveText() {
    if (busy || stage != SendStage.picking) return;
    _leaveTextMode();
    if (_text.isNotEmpty) {
      _text = '';
      _textBytes = null;
    }
    clearShownTextCache();
    notifyListeners();
  }

  /// The box changed.
  void setText(String v) {
    if (v == _text) return;
    _text = v;
    _textBytes = null;
    textNotice = TextNotice.none;
    notifyListeners();
  }

  /// Send clipboard: the clipboard's text, into an empty box. A text
  /// already typed is kept, and the screen says so.
  Future<void> pasteClipboard() async {
    if (_disposed || busy) return;
    if (stage != SendStage.picking) reset();
    // As with a shared text: the text is what the person chose last.
    cancelShares();
    textMode = true;
    textNotice = TextNotice.none;
    final generation = _generation;
    final resets = _resets;
    notifyListeners();
    String? clip;
    try {
      clip = await _clipboard.read();
    } on PlatformException catch (e) {
      debugPrint('clipboard: $e');
    }
    if (_disposed || generation != _generation) return;
    if (resets != _resets || busy || !textMode) return;
    if (_text.isNotEmpty) {
      textNotice = TextNotice.clipboardKept;
    } else if (clip == null || clip.isEmpty) {
      textNotice = TextNotice.clipboardEmpty;
    } else {
      setText(clip);
      return;
    }
    notifyListeners();
  }

  /// A text shared from another app, or selected there and sent (#326).
  /// It is the thing the person chose last: it takes the place of a text
  /// in the box, and of files still being copied from a share, which stop.
  /// Files already chosen stay, for when the person goes back to them.
  /// False while a transfer runs: then it is not taken.
  bool takeText(String t) {
    if (busy) return false;
    if (stage != SendStage.picking) reset();
    cancelShares();
    textMode = true;
    _text = '';
    setText(t);
    return true;
  }

  void setStrong(bool v) {
    strong = v;
    notifyListeners();
  }

  Future<void> start() async {
    // Not while the picker or a share copies: the list is about to change
    // (#269).
    if (!canStart || busy || _picking || sharing) return;
    final sendText = textMode;
    stage = SendStage.preparing;
    error = null;
    addFailed = false;
    final generation = ++_generation;
    final stopper = _repo.newStopper();
    _stopper = stopper;
    _keepGoing(bytes: sendText ? textBytes : estimatedBytes);
    notifyListeners();
    final SendSession session;
    try {
      session = sendText
          ? await _repo.prepareSendText(_text, strong: strong, stopper: stopper)
          : await _repo.prepareSend(
              _files.map((f) => f.path).toList(),
              strong: strong,
              stopper: stopper,
            );
    } on TransferError catch (e) {
      if (generation == _generation) _fail(e);
      return;
    } catch (e) {
      // Not from the core (a file that went away, a platform error): still
      // a failure, so the screen and the keep-alive do not hang.
      if (generation == _generation) {
        _fail(TransferError(kind: ErrorKind.other, detail: '$e', cause: ''));
      }
      return;
    }
    if (generation != _generation || _stopper != stopper) {
      // Prepared just before a stop: release the code now, not at GC.
      session.dispose();
      if (generation == _generation && stage == SendStage.preparing) {
        stopToSelection();
      }
      return;
    }
    code = session.code;
    total = session.totalBytes;
    stage = SendStage.waiting;
    notifyListeners();
    _sub = _repo
        .runSend(session, stopper)
        .listen(
          _onEvent,
          onError: (Object e) {
            if (generation != _generation) return;
            _fail(
              e is TransferError
                  ? e
                  : TransferError(
                      kind: ErrorKind.other,
                      detail: '$e',
                      cause: '',
                    ),
            );
          },
          onDone: () {
            if (generation != _generation || !busy) return;
            _fail(
              const TransferError(
                kind: ErrorKind.other,
                detail: 'transfer stream closed unexpectedly',
                cause: '',
              ),
            );
          },
        );
  }

  void _onEvent(TransferEvent e) {
    switch (e.kind) {
      case EventKind.waiting:
        stage = SendStage.waiting;
      case EventKind.connected:
        words = e.words;
        stage = SendStage.connected;
      case EventKind.progress:
        done = e.done;
        total = e.total;
        stage = SendStage.transferring;
      case EventKind.finished:
        final s = e.summary;
        if (textMode && s != null && s.filesFailed > 0) {
          // The receiver found the text damaged and did not show it.
          _fail(
            const TransferError(
              kind: ErrorKind.textDamaged,
              detail: 'the receiver found the text damaged',
              cause: '',
            ),
          );
          return;
        }
        summary = s;
        stage = SendStage.done;
        _cleanUp();
      case EventKind.failed:
        _fail(
          e.error ??
              const TransferError(kind: ErrorKind.other, detail: '', cause: ''),
        );
        return;
    }
    notifyListeners();
  }

  void _fail(TransferError e) {
    error = e;
    stage = SendStage.failed;
    _cleanUp();
    notifyListeners();
  }

  void _cleanUp() {
    _sub?.cancel();
    _sub = null;
    _release();
  }

  /// Keep the send going while the person shares the code in another app
  /// (#194). The notification's Stop stops it.
  void _keepGoing({int? bytes}) {
    _keptAlive = true;
    unawaited(
      _keeper.begin(
        TransferDirection.sending,
        _stoppedFromNotice,
        bytes: bytes,
      ),
    );
  }

  /// Stop on the notification. While preparing, return to selection so a
  /// late prepareSend() cannot flash a dead code; once waiting or moving,
  /// stop the core transfer as usual.
  void _stoppedFromNotice() {
    if (stage == SendStage.preparing) {
      stopToSelection();
    } else {
      cancel();
    }
  }

  void _release() {
    if (!_keptAlive) return;
    _keptAlive = false;
    unawaited(_keeper.end());
  }

  /// Stop the transfer, at whatever stage it is in. The receiver is told.
  void cancel() {
    final s = _stopper;
    _stopper = null;
    if (s != null) _repo.stop(s);
  }

  /// Stop the active send and return to choosing, keeping the files or
  /// text already selected so they do not have to be chosen again (#591).
  void stopToSelection() {
    if (!busy) return;
    cancel();
    _generation++;
    _sub?.cancel();
    _sub = null;
    _release();
    stage = SendStage.picking;
    code = null;
    words = const [];
    done = 0;
    total = 0;
    summary = null;
    error = null;
    notifyListeners();
  }

  /// Back to an empty selection.
  void reset() {
    cancel();
    _generation++;
    _resets++;
    _sub?.cancel();
    _sub = null;
    _release();
    _files.clear();
    textMode = false;
    _text = '';
    _textBytes = null;
    clearShownTextCache();
    textNotice = TextNotice.none;
    addFailed = false;
    // The picker keeps copies of picked files in the app cache, and shares
    // in the app's storage; drop them. A share still copying stops.
    unawaited(_source.clearCopies());
    unawaited(_shares.drop({..._pendingShares, ..._addedShares}));
    _pendingShares.clear();
    _addedShares.clear();
    stage = SendStage.picking;
    code = null;
    words = const [];
    done = 0;
    total = 0;
    summary = null;
    error = null;
    notifyListeners();
  }

  bool _disposed = false;

  @override
  void dispose() {
    _disposed = true;
    cancel();
    _generation++;
    _resets++;
    _sub?.cancel();
    _release();
    clearShownTextCache();
    super.dispose();
  }
}
