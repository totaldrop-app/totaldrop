// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import 'theme.dart';

/// The TotalDrop mark, "Beam Drop" (ADR 0030): an upright geometric droplet
/// cleanly split by a 45-degree negative-space transfer beam into upper-left
/// sender and lower-right receiver halves. While a transfer runs, the two
/// halves breathe diagonally across the beam; the droplet never rotates.
///
/// At rest it matches `assets/logo.svg` exactly. It keeps its Monochrome Ink
/// colours in every theme: Obsidian Ink on light backgrounds, Chalk White on
/// dark ones.
class TotalDropMark extends StatefulWidget {
  const TotalDropMark({
    super.key,
    this.size = 96,
    this.sending = false,
    this.done = false,
  });

  final double size;

  /// Whether the in-app Beam Pulse transfer animation runs (see
  /// docs/tasarim.md, "Motion").
  final bool sending;

  /// The file arrived: the two halves unite into one droplet carrying an
  /// inverse check.
  final bool done;

  @override
  State<TotalDropMark> createState() => _TotalDropMarkState();
}

class _TotalDropMarkState extends State<TotalDropMark>
    with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(
    vsync: this,
    duration: MarkMotion.loop,
  );

  bool _shouldMove(BuildContext context) =>
      widget.sending &&
      !widget.done &&
      !(MediaQuery.maybeDisableAnimationsOf(context) ?? false);

  void _sync() {
    if (!mounted) return;
    if (_shouldMove(context)) {
      if (!_c.isAnimating) _c.repeat();
    } else {
      // Back to rest, so the next transfer starts the loop from the beginning.
      _c
        ..stop()
        ..value = 0;
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _sync();
  }

  @override
  void didUpdateWidget(TotalDropMark old) {
    super.didUpdateWidget(old);
    _sync();
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    return Semantics(
      label: 'TotalDrop',
      image: true,
      child: RepaintBoundary(
        child: AnimatedBuilder(
          animation: _c,
          builder: (context, _) => CustomPaint(
            size: Size.square(widget.size),
            painter: _MarkPainter(
              offset: _shouldMove(context) ? MarkMotion.offset(_c.value) : 0,
              dark: dark,
              done: widget.done,
            ),
          ),
        ),
      ),
    );
  }
}

/// The in-app transfer animation's timing, shared with the Linux app
/// (Mark.qml): the two halves open diagonally across the 45-degree transfer
/// beam over 0.8 s, close back over 0.8 s, and rest for 0.8 s (2.4 s loop).
abstract final class MarkMotion {
  static const loop = Duration(milliseconds: 2400);

  /// Peak per-half diagonal translation in the 112-unit box.
  static const maxOffset = 2.0;
  static const _ease = Cubic(0.65, 0, 0.35, 1);

  /// Per-half diagonal translation at [t] (0..1 through the loop), in
  /// 112-unit coordinates: 0 at rest, [maxOffset] at peak beam separation.
  static double offset(double t) {
    final phase = t.clamp(0.0, 1.0) * 3;
    if (phase < 1) return _ease.transform(phase) * maxOffset;
    if (phase < 2) return (1 - _ease.transform(phase - 1)) * maxOffset;
    return 0;
  }
}

/// The Beam Drop mark's geometry in the SVG's units (viewBox 0 0 112 112):
/// a base circle of radius 35 around (56, 62.5) with 90-degree tangents rising
/// to the apex at (56, 13), cleanly bisected by a 9.5-unit 45-degree beam.
abstract final class MarkGeometry {
  static const centre = Offset(56, 62.5);
  static const radius = 35.0;
  static const apex = Offset(56, 13);

  /// The upper-left sender half.
  static Path upperHalf() => Path()
    ..moveTo(56, 13)
    ..lineTo(77.39, 34.39)
    ..lineTo(28.12, 83.66)
    ..arcToPoint(
      const Offset(31.25, 37.75),
      radius: const Radius.circular(radius),
    )
    ..close();

  /// The lower-right receiver half.
  static Path lowerHalf() => Path()
    ..moveTo(83.88, 41.34)
    ..arcToPoint(
      const Offset(34.84, 90.38),
      radius: const Radius.circular(radius),
    )
    ..close();

  /// The resting Beam Drop mark: both halves combined.
  static Path shape() => Path()
    ..addPath(upperHalf(), Offset.zero)
    ..addPath(lowerHalf(), Offset.zero);

  /// The unified intact droplet shown when a file has arrived.
  static Path solidDroplet() => Path()
    ..moveTo(56, 13)
    ..lineTo(80.75, 37.75)
    ..arcToPoint(
      const Offset(31.25, 37.75),
      radius: const Radius.circular(radius),
      largeArc: true,
    )
    ..close();

  /// The check drawn inside the unified droplet when a file has arrived.
  static Path check() => Path()
    ..moveTo(41, 63)
    ..lineTo(52, 74)
    ..lineTo(72, 52);
}

class _MarkPainter extends CustomPainter {
  _MarkPainter({required this.offset, required this.dark, required this.done});

  /// Per-half diagonal translation in 112-unit coordinates.
  final double offset;
  final bool dark;
  final bool done;

  static final Path _upperHalf = MarkGeometry.upperHalf();
  static final Path _lowerHalf = MarkGeometry.lowerHalf();
  static final Path _solidDroplet = MarkGeometry.solidDroplet();
  static final Path _check = MarkGeometry.check();

  @override
  void paint(Canvas canvas, Size size) {
    final fill = Paint()
      ..color = dark ? Brand.markDark : Brand.markLight
      ..isAntiAlias = true;
    canvas.scale(size.width / 112);
    if (done) {
      canvas
        ..drawPath(_solidDroplet, fill)
        ..drawPath(
          _check,
          Paint()
            ..style = PaintingStyle.stroke
            ..strokeWidth = 9
            ..strokeCap = StrokeCap.round
            ..strokeJoin = StrokeJoin.round
            ..color = dark ? Brand.markOnDark : Brand.markOnLight
            ..isAntiAlias = true,
        );
      return;
    }
    canvas
      ..save()
      ..translate(-offset, -offset)
      ..drawPath(_upperHalf, fill)
      ..restore()
      ..save()
      ..translate(offset, offset)
      ..drawPath(_lowerHalf, fill)
      ..restore();
  }

  @override
  bool shouldRepaint(_MarkPainter old) =>
      old.offset != offset || old.dark != dark || old.done != done;
}
