// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:totaldrop/ui/core/mark.dart';

// The Beam Drop mark's shape and in-app Beam Pulse timing must match the
// SVGs, the website, and the Linux app (ADR 0030; docs/tasarim.md).
void main() {
  test('the Beam Pulse loop lasts 2.4 s: 0.8 s open, close, and rest', () {
    expect(MarkMotion.loop, const Duration(milliseconds: 2400));
    expect(MarkMotion.maxOffset, 2.0);
  });

  test('the pulse opens, closes, rests at zero, and ends at rest', () {
    expect(MarkMotion.offset(0), 0);
    expect(MarkMotion.offset(1 / 3), closeTo(MarkMotion.maxOffset, 1e-9));
    expect(MarkMotion.offset(2 / 3), closeTo(0, 1e-9));
    expect(MarkMotion.offset(0.85), 0);
    expect(MarkMotion.offset(1), 0);
  });

  test('the pulse is symmetric and monotonic in each phase', () {
    // cubic-bezier(0.65, 0, 0.35, 1) passes (0.5, 0.5).
    expect(MarkMotion.offset(1 / 6), closeTo(MarkMotion.maxOffset / 2, 1e-3));
    expect(MarkMotion.offset(3 / 6), closeTo(MarkMotion.maxOffset / 2, 1e-3));
    // Slow start during the opening phase.
    expect(MarkMotion.offset(0.1 / 3), lessThan(0.05 * MarkMotion.maxOffset));
    var last = 0.0;
    for (var i = 0; i <= 300; i++) {
      final at = MarkMotion.offset(i / 900);
      expect(at, greaterThanOrEqualTo(last - 1e-12));
      last = at;
    }
    for (var i = 300; i <= 600; i++) {
      final at = MarkMotion.offset(i / 900);
      expect(at, lessThanOrEqualTo(last + 1e-12));
      last = at;
    }
  });

  test('the Beam Drop geometry matches its 112-unit specification', () {
    final shape = MarkGeometry.shape();
    // Path.getBounds returns the conic control-point hull for arcs, so verify
    // the exact apex vertex and probe each cardinal curve edge directly.
    expect(shape.getBounds().top, closeTo(13, 1e-6));
    expect(shape.contains(const Offset(56, 13.5)), isTrue);
    expect(shape.contains(const Offset(56, 12.9)), isFalse);
    expect(shape.contains(const Offset(21.1, 62.5)), isTrue);
    expect(shape.contains(const Offset(20.9, 62.5)), isFalse);
    expect(shape.contains(const Offset(90.9, 62.5)), isTrue);
    expect(shape.contains(const Offset(91.1, 62.5)), isFalse);
    expect(shape.contains(const Offset(56, 97.4)), isTrue);
    expect(shape.contains(const Offset(56, 97.6)), isFalse);
    // Upper-left and lower-right halves are filled; the 45-degree transfer
    // beam through (56, 62.5) is empty negative space.
    expect(shape.contains(const Offset(42, 46)), isTrue);
    expect(shape.contains(const Offset(70, 74)), isTrue);
    expect(shape.contains(MarkGeometry.centre), isFalse);
    // Outside the droplet silhouette is empty.
    expect(shape.contains(const Offset(20, 20)), isFalse);
    expect(shape.contains(const Offset(92, 20)), isFalse);
    // In Done state the two halves unite and fill the centre.
    expect(MarkGeometry.solidDroplet().contains(MarkGeometry.centre), isTrue);
  });

  // Every copy of the mark uses the same canonical Beam Drop path (ADR 0030).
  const path =
      'M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75Z'
      'M83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z';
  test('the SVGs, the icon script, and the site draw the same path', () {
    for (final f in [
      'assets/logo.svg',
      'android/app/src/main/res/drawable/ic_stat_transfer.xml',
      '../site/public/favicon.svg',
      '../site/public/index.html',
      '../packaging/linux/app.totaldrop.TotalDrop.svg',
      '../packaging/linux/app.totaldrop.TotalDrop-symbolic.svg',
      '../packaging/render-icons.sh',
    ]) {
      expect(File(f).readAsStringSync(), contains(path), reason: f);
    }
  });

  test('the Linux app matches Beam Drop geometry and Beam Pulse timing', () {
    final qml = File('../linux/qml/Mark.qml')
        .readAsStringSync()
        .replaceAll(RegExp(r'\s+'), ' ');
    for (final needle in [
      'startX: 56.00 * root.unit; startY: 13.00 * root.unit',
      'PathLine { x: 77.39 * root.unit; y: 34.39 * root.unit }',
      'PathLine { x: 28.12 * root.unit; y: 83.66 * root.unit }',
      'x: 31.25 * root.unit; y: 37.75 * root.unit',
      'radiusX: 35.00 * root.unit; radiusY: 35.00 * root.unit',
      'startX: 83.88 * root.unit; startY: 41.34 * root.unit',
      'x: 34.84 * root.unit; y: 90.38 * root.unit',
      'PathLine { x: 80.75 * root.unit; y: 37.75 * root.unit }',
      'useLargeArc: true',
      'startX: 41 * root.unit; startY: 63 * root.unit',
      'PathLine { x: 52 * root.unit; y: 74 * root.unit }',
      'PathLine { x: 72 * root.unit; y: 52 * root.unit }',
      'duration: 800',
      'PauseAnimation { duration: 800 }',
      '[0.65, 0, 0.35, 1, 1, 1]',
      'Pulse { from: 0; to: 2.0 }',
      'Pulse { from: 2.0; to: 0 }',
    ]) {
      expect(qml, contains(needle));
    }
    final theme = File('../linux/qml/Theme.qml').readAsStringSync();
    expect(theme, contains('mark: dark ? "#F2F4F8" : "#14161D"'));
    expect(theme, contains('markOn: dark ? "#14161D" : "#FFFFFF"'));
  });

  testWidgets('it pulses while sending', (tester) async {
    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: Center(child: TotalDropMark(sending: true)),
      ),
    );
    await tester.pump(const Duration(milliseconds: 300));
    expect(tester.hasRunningAnimations, isTrue);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('it stays still when animations are off', (tester) async {
    await tester.pumpWidget(
      const MediaQuery(
        data: MediaQueryData(disableAnimations: true),
        child: Directionality(
          textDirection: TextDirection.ltr,
          child: Center(child: TotalDropMark(sending: true)),
        ),
      ),
    );
    await tester.pump(const Duration(seconds: 1));
    expect(tester.hasRunningAnimations, isFalse);
  });

  testWidgets('it stays still when done', (tester) async {
    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: Center(child: TotalDropMark(sending: true, done: true)),
      ),
    );
    await tester.pump(const Duration(milliseconds: 300));
    expect(tester.hasRunningAnimations, isFalse);
  });
}
