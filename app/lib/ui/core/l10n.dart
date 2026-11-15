// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/semantics.dart';
import 'package:intl/intl.dart' as intl;
import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../../src/rust/api/l10n.dart' as rust;

/// The language for the device's preferences, chosen the same way as the
/// Linux app and the command line (ADR 0008): CLDR fallback chains and
/// likely scripts, so `zh-HK` gets Traditional Chinese and `pt-AO` gets
/// `pt-PT`. Flutter's own choice would match on the language code alone.
Locale resolveLocale(List<Locale>? preferred, Iterable<Locale> supported) {
  final tags = {for (final l in supported) l.toLanguageTag(): l};
  final chosen = rust.negotiateLocale(
    preferences: [
      for (final l in preferred ?? const <Locale>[]) l.toLanguageTag(),
    ],
    available: tags.keys.toList(),
  );
  return tags[chosen] ?? const Locale('en');
}

/// The localized strings and explicit direction for a safety-critical key
/// (#509, #674). Calls [rust.needsEnglish] once and returns English strings
/// with [TextDirection.ltr] while its translation is an unreviewed draft, or
/// the screen's own localization with `null` direction once reviewed.
(AppLocalizations, TextDirection?) safeL10nWithDirection(
  BuildContext context,
  String key,
) {
  final tag = Localizations.localeOf(context).toLanguageTag();
  if (rust.needsEnglish(tag: tag, key: key)) {
    return (lookupAppLocalizations(const Locale('en')), TextDirection.ltr);
  }
  return (AppLocalizations.of(context), null);
}

/// The app's strings, except that a safety-critical string (verification,
/// a wrong code, accept or decline) comes in English while its translation
/// in this language is an unreviewed draft.
AppLocalizations safeL10n(BuildContext context, String key) =>
    safeL10nWithDirection(context, key).$1;

/// Left-to-right when [safeL10n] falls back to English (#509), null when
/// the language's own translation is shown so it keeps the screen's
/// direction.
TextDirection? safeDirection(BuildContext context, String key) =>
    safeL10nWithDirection(context, key).$2;

/// Whether some text in the current language is an unreviewed draft.
bool hasDraftTranslation(BuildContext context) => rust.hasDraftTranslation(
  tag: Localizations.localeOf(context).toLanguageTag(),
);

bool _isPrintableAscii(String s) {
  for (var i = 0; i < s.length; i++) {
    final c = s.codeUnitAt(i);
    if (c < 0x20 || c > 0x7E) return false;
  }
  return true;
}

/// A file name with hidden direction and control characters shown, not obeyed.
/// Printable ASCII (`0x20..0x7E`) holds none of them and skips the bridge.
String revealControls(String name) =>
    _isPrintableAscii(name) ? name : rust.revealControls(name: name);

/// A text as it is shown (#326): hidden characters named, at most
/// `SHOWN_CHARS` characters. The last answer is kept: a screen asks again
/// on every rebuild, and a text may be a megabyte long.
rust.ShownText shownText(String text) {
  final last = _lastShown;
  if (last != null && identical(last.$1, text)) return last.$2;
  final shown = rust.shownText(text: text);
  _lastShown = (text, shown);
  return shown;
}

(String, rust.ShownText)? _lastShown;

/// Drops the cached shown text and parsed URL so plaintext secrets are not
/// retained after leaving or resetting a transfer (#757).
void clearShownTextCache() {
  _lastShown = null;
  _lastWebUrl = null;
}

/// Normalized ASCII `http://` or `https://` URL when [text] is a single safe
/// web link (#53), or `null` otherwise.
String? singleWebUrl(String text) {
  final last = _lastWebUrl;
  if (last != null && identical(last.$1, text)) return last.$2;
  final url = rust.singleWebUrl(text: text);
  _lastWebUrl = (text, url);
  return url;
}

(String, String?)? _lastWebUrl;

/// The locale for numbers: the device's region (its first locale, so a
/// device set to en-DE writes "1,5 MB"), or the app language when intl
/// does not know the device's locale.
String _numberLocale(AppLocalizations l) {
  final device = WidgetsBinding.instance.platformDispatcher.locale
      .toLanguageTag();
  for (final candidate in [device, l.localeName]) {
    try {
      intl.NumberFormat.decimalPattern(candidate);
      return candidate;
    } catch (_) {
      // Not a locale intl has data for: try the next one.
    }
  }
  return 'en';
}

/// "1.5 MB" in the region's format: one decimal below 10 of a unit, whole
/// numbers above, the next unit once the rounded value reaches 1000. The
/// same rules as the Rust programs. `numberLocale` is for tests.
String formatBytes(AppLocalizations l, int bytes, {String? numberLocale}) {
  final locale = numberLocale ?? _numberLocale(l);
  if (bytes < 1000) {
    return l.sizeBytes(intl.NumberFormat.decimalPattern(locale).format(bytes));
  }
  final units = [l.sizeKB, l.sizeMB, l.sizeGB, l.sizeTB, l.sizePB];
  var divisor = BigInt.from(1000);
  final n = BigInt.from(bytes);
  for (var unit = 0; unit < units.length; unit++) {
    final half = divisor ~/ BigInt.two;
    final tenths = (n * BigInt.from(10) + half) ~/ divisor;
    final whole = (n + half) ~/ divisor;
    if (whole < BigInt.from(1000) || unit == units.length - 1) {
      final String value;
      if (tenths < BigInt.from(100)) {
        final f = intl.NumberFormat.decimalPattern(locale)
          ..minimumFractionDigits = 1
          ..maximumFractionDigits = 1;
        value = f.format(tenths.toInt() / 10);
      } else {
        value = intl.NumberFormat.decimalPattern(locale).format(whole.toInt());
      }
      return units[unit](value);
    }
    divisor *= BigInt.from(1000);
  }
  return l.sizePB(bytes.toString());
}

/// "50%" in the region's format, like the sizes beside it: a Turkish
/// region writes "%50", a German one "50 %" (#483). Rounded down, so the
/// screen never reads 100% while bytes are still arriving, as on Linux.
/// `numberLocale` is for tests.
String formatPercent(
  AppLocalizations l,
  int done,
  int total, {
  String? numberLocale,
}) {
  final locale = numberLocale ?? _numberLocale(l);
  return intl.NumberFormat.percentPattern(locale)
      .format(wholePercent(done, total) / 100);
}

/// The whole percent of [done] in [total], rounded down so that 100 means
/// finished. The text and the progress bar's value read by a screen reader
/// both use it (#483).
int wholePercent(int done, int total) =>
    total <= 0 ? 0 : (done * 100 ~/ total).clamp(0, 100);

/// A value from outside the translation (a version, a folder, a byte size)
/// placed in a sentence or label. Isolated, it keeps its own direction in a
/// right-to-left language: "0.2.0-beta.2" would otherwise show as
/// "beta.2-0.2.0", and "1 B" as "B 1" (#493). Translations never contain
/// these characters; only the code adds them.
String isolate(String value) => '\u2068$value\u2069';

final _strongLetter = RegExp(r'^\p{L}$', unicode: true);

// Approximation of Bidi_Class R/AL covering the app's RTL scripts.
bool _isRtlScript(int rune) =>
    (rune >= 0x0590 && rune <= 0x08FF) ||
    (rune >= 0xFB1D && rune <= 0xFDFF) ||
    (rune >= 0xFE70 && rune <= 0xFEFF) ||
    (rune >= 0x10800 && rune <= 0x10FFF) ||
    (rune >= 0x1E800 && rune <= 0x1EEFF);

/// Direction of [text] from its first strong character outside isolate spans
/// (Unicode UAX #9 rules P2–P3), defaulting to left to right when [text] has
/// no strong character (#493). Digits, emoji, and punctuation in every script
/// are weak or neutral, so `"0 Rapport.pdf"` and `"٠٫٥ Report.pdf"` stay left
/// to right while `"📄 تقرير.pdf"` lays out right to left. Isolate spans and
/// LRM/RLM/ALM marks are handled for full UAX #9 compliance even if a caller
/// passes raw text that did not go through [revealControls].
TextDirection firstStrongDirection(String text) {
  var isolateDepth = 0;
  for (final rune in text.runes) {
    if (rune >= 0x2066 && rune <= 0x2068) {
      isolateDepth += 1;
      continue;
    }
    if (rune == 0x2069) {
      if (isolateDepth > 0) isolateDepth -= 1;
      continue;
    }
    if (isolateDepth > 0) continue;
    if (rune == 0x200E) return TextDirection.ltr;
    if (rune == 0x200F || rune == 0x061C) return TextDirection.rtl;
    if (_strongLetter.hasMatch(String.fromCharCode(rune))) {
      return _isRtlScript(rune) ? TextDirection.rtl : TextDirection.ltr;
    }
  }
  return TextDirection.ltr;
}

/// Invisible format characters a code can pick up when it is copied, as
/// inclusive ranges: the soft hyphen, the Arabic letter mark, the zero-width
/// space, non-joiner and joiner, the left-to-right and right-to-left marks,
/// the embeddings and overrides with their pop, the word joiner, the
/// isolates with theirs, and the byte order mark. The same list as
/// `INVISIBLE_FORMAT` in crates/totaldrop-proto/src/lib.rs, which the code
/// parser strips; test/paste_code_test.dart checks that they match.
const invisibleFormat = <(int, int)>[
  (0x00AD, 0x00AD),
  (0x061C, 0x061C),
  (0x200B, 0x200F),
  (0x202A, 0x202E),
  (0x2060, 0x2060),
  (0x2066, 0x2069),
  (0xFEFF, 0xFEFF),
];

final _invisibleFormat = RegExp(
  '[${invisibleFormat.map((r) => '${_char(r.$1)}-${_char(r.$2)}').join()}]',
);

String _char(int code) => String.fromCharCode(code);

/// [value] without [invisibleFormat] characters: the reverse of [isolate],
/// for text that comes back in, such as a pasted message holding a code.
String stripInvisibleFormat(String value) =>
    value.replaceAll(_invisibleFormat, '');

/// Text that must read left to right in every language (the transfer code,
/// the verification words), spoken by screen readers with an English voice.
class LtrEnglish extends StatelessWidget {
  const LtrEnglish(this.text, {super.key, this.style, this.textAlign});

  final String text;
  final TextStyle? style;
  final TextAlign? textAlign;

  @override
  Widget build(BuildContext context) {
    return Directionality(
      textDirection: TextDirection.ltr,
      child: Semantics(
        attributedLabel: AttributedString(
          text,
          attributes: [
            LocaleStringAttribute(
              range: TextRange(start: 0, end: text.length),
              locale: const Locale('en'),
            ),
          ],
        ),
        excludeSemantics: true,
        child: Text(text, style: style, textAlign: textAlign),
      ),
    );
  }
}

/// Renders a safety-critical [text] with [textDirection] and, when
/// [textDirection] is [TextDirection.ltr] (an English fallback in an
/// unreviewed locale), attaches an English [LocaleStringAttribute] so
/// TalkBack speaks it with an English voice instead of the screen's RTL
/// voice (#674).
class SafeText extends StatelessWidget {
  const SafeText(
    this.text, {
    super.key,
    this.textDirection,
    this.style,
    this.textAlign,
  });

  final String text;
  final TextDirection? textDirection;
  final TextStyle? style;
  final TextAlign? textAlign;

  @override
  Widget build(BuildContext context) {
    final child = Text(
      text,
      style: style,
      textAlign: textAlign,
      textDirection: textDirection,
    );
    if (textDirection != TextDirection.ltr) return child;
    return Semantics(
      attributedLabel: AttributedString(
        text,
        attributes: [
          LocaleStringAttribute(
            range: TextRange(start: 0, end: text.length),
            locale: const Locale('en'),
          ),
        ],
      ),
      excludeSemantics: true,
      child: child,
    );
  }
}
