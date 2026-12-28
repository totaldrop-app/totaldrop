// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:totaldrop/main.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('bundled OFL-1.1 font licenses are registered once', () async {
    registerBundledFontLicenses();
    registerBundledFontLicenses();

    final collected = <String, List<String>>{};
    await for (final entry in LicenseRegistry.licenses) {
      final text = entry.paragraphs.map((p) => p.text).join('\n');
      for (final pkg in entry.packages) {
        collected.putIfAbsent(pkg, () => []).add(text);
      }
    }

    for (final font in ['AtkinsonHyperlegible', 'BricolageGrotesque']) {
      final texts = collected[font];
      expect(texts, isNotNull, reason: 'missing license entry for $font');
      expect(texts!.length, 1, reason: 'duplicate license entry for $font');
      expect(texts.single, contains('SIL OPEN FONT LICENSE Version 1.1'));
    }
  });
}
