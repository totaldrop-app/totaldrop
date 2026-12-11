// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Shapes
import app.totaldrop

// The Beam Drop mark (ADR 0030): an upright geometric droplet cleanly split
// by a 45-degree negative-space transfer beam into upper-left sender and
// lower-right receiver halves. While `sending`, it plays the in-app Beam
// Pulse animation matching mark.dart's MarkMotion (docs/tasarim.md,
// "Motion"): the two halves open diagonally by 2.0 units over 0.8 s, close
// back over 0.8 s on cubic-bezier(0.65, 0, 0.35, 1), and rest for 0.8 s
// (2.4 s loop). The droplet never rotates. When `done`, the two halves unite
// into one intact droplet carrying an inverse check.
Item {
    id: root

    property real size: 96
    property bool sending: false
    property bool done: false

    implicitWidth: size
    implicitHeight: size
    width: size
    height: size

    Accessible.role: Accessible.Graphic
    Accessible.name: "TotalDrop"

    readonly property real unit: size / 112
    readonly property bool moving: sending && !done && !Theme.reducedMotion && visible

    // Per-half diagonal translation in 112-unit coordinates (0 at rest, 2.0 at peak).
    property real offset: 0

    // Upper-left sender half.
    Shape {
        id: upperHalf
        objectName: "upperHalf"
        anchors.fill: parent
        visible: !root.done
        preferredRendererType: Shape.CurveRenderer
        antialiasing: true
        transform: Translate {
            x: -root.offset * root.unit
            y: -root.offset * root.unit
        }

        ShapePath {
            fillColor: Theme.mark
            strokeColor: "transparent"
            startX: 56.00 * root.unit; startY: 13.00 * root.unit
            PathLine { x: 77.39 * root.unit; y: 34.39 * root.unit }
            PathLine { x: 28.12 * root.unit; y: 83.66 * root.unit }
            PathArc {
                x: 31.25 * root.unit; y: 37.75 * root.unit
                radiusX: 35.00 * root.unit; radiusY: 35.00 * root.unit
            }
            PathLine { x: 56.00 * root.unit; y: 13.00 * root.unit }
        }
    }

    // Lower-right receiver half.
    Shape {
        id: lowerHalf
        objectName: "lowerHalf"
        anchors.fill: parent
        visible: !root.done
        preferredRendererType: Shape.CurveRenderer
        antialiasing: true
        transform: Translate {
            x: root.offset * root.unit
            y: root.offset * root.unit
        }

        ShapePath {
            fillColor: Theme.mark
            strokeColor: "transparent"
            startX: 83.88 * root.unit; startY: 41.34 * root.unit
            PathArc {
                x: 34.84 * root.unit; y: 90.38 * root.unit
                radiusX: 35.00 * root.unit; radiusY: 35.00 * root.unit
            }
            PathLine { x: 83.88 * root.unit; y: 41.34 * root.unit }
        }
    }

    // Unified droplet with inverse check when the file has arrived.
    Shape {
        id: doneMark
        objectName: "doneMark"
        anchors.fill: parent
        visible: root.done
        preferredRendererType: Shape.CurveRenderer
        antialiasing: true

        ShapePath {
            fillColor: Theme.mark
            strokeColor: "transparent"
            startX: 56.00 * root.unit; startY: 13.00 * root.unit
            PathLine { x: 80.75 * root.unit; y: 37.75 * root.unit }
            PathArc {
                x: 31.25 * root.unit; y: 37.75 * root.unit
                radiusX: 35.00 * root.unit; radiusY: 35.00 * root.unit
                useLargeArc: true
            }
            PathLine { x: 56.00 * root.unit; y: 13.00 * root.unit }
        }

        ShapePath {
            strokeColor: Theme.markOn
            strokeWidth: 9 * root.unit
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            startX: 41 * root.unit; startY: 63 * root.unit
            PathLine { x: 52 * root.unit; y: 74 * root.unit }
            PathLine { x: 72 * root.unit; y: 52 * root.unit }
        }
    }

    // Beam Pulse: 0.8 s open, 0.8 s close, 0.8 s rest (2.4 s loop), as in mark.dart's MarkMotion.
    component Pulse: NumberAnimation {
        target: root; property: "offset"
        duration: 800
        easing.type: Easing.BezierSpline
        easing.bezierCurve: [0.65, 0, 0.35, 1, 1, 1]
    }
    SequentialAnimation {
        running: root.moving
        loops: Animation.Infinite
        Pulse { from: 0; to: 2.0 }
        Pulse { from: 2.0; to: 0 }
        PauseAnimation { duration: 800 }
        onStopped: root.offset = 0
    }

    onMovingChanged: if (!moving) offset = 0
}
