// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtTest
import app.totaldrop

// Acceptance test suite for:
// - Headless QML theme property bindings (Theme.controlRadius, Theme.highContrast)
// - Reduced motion theme tests
// - High-contrast appearance and WCAG AAA compliance
Item {
    id: host
    width: 600
    height: 600

    Component {
        id: primaryButtonComponent
        PrimaryButton {
            text: "Primary Action"
        }
    }

    Component {
        id: secondaryButtonComponent
        SecondaryButton {
            text: "Secondary Action"
        }
    }

    Component {
        id: fieldComponent
        Field {
            placeholderText: "Enter value"
            width: 300
        }
    }

    Component {
        id: toggleComponent
        Toggle {
            text: "Option Toggle"
            checked: false
        }
    }

    Component {
        id: actionCardComponent
        ActionCard {
            title: "Card Title"
            body: "Card Description"
            width: 320
        }
    }

    Component {
        id: dividerComponent
        Divider {
            width: 400
        }
    }

    Component {
        id: markComponent
        Mark {
            size: 112
        }
    }

    TestCase {
        id: tc
        name: "ThemeAccessibility"
        when: windowShown

        function init() {
            failOnWarning(/.*/)
            Theme.reducedMotion = true
        }

        function cleanup() {
            Theme.reducedMotion = true
        }

        // Relative luminance helper matching WCAG 2.1 formula
        function linearChannel(c) {
            return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4)
        }

        function relativeLuminance(c) {
            return 0.2126 * linearChannel(c.r) + 0.7152 * linearChannel(c.g) + 0.0722 * linearChannel(c.b)
        }

        function contrastRatio(c1, c2) {
            const l1 = relativeLuminance(c1)
            const l2 = relativeLuminance(c2)
            const lighter = Math.max(l1, l2)
            const darker = Math.min(l1, l2)
            return (lighter + 0.05) / (darker + 0.05)
        }

        // 1. Theme Property Bindings
        function test_theme_property_bindings() {
            verify(Theme.controlRadius !== undefined, "Theme.controlRadius must be defined")
            verify(Theme.radius !== undefined, "Theme.radius must be defined")
            verify(typeof Theme.controlRadius === "number", "controlRadius must be a number")
            verify(Theme.controlRadius >= 0, "controlRadius must be non-negative")
            verify(Theme.controlRadius <= Theme.radius, "controlRadius must be bounded by radius")

            verify(Theme.highContrast !== undefined, "Theme.highContrast must be defined")
            verify(typeof Theme.highContrast === "boolean", "highContrast must be boolean")

            verify(Theme.borderWidth !== undefined, "Theme.borderWidth must be defined")
            compare(Theme.borderWidth, Theme.highContrast ? 2 : 1)
        }

        // 2. Control Radii and Border Bindings on Core Controls
        function test_controls_bind_theme_metrics() {
            const btn = createTemporaryObject(primaryButtonComponent, host)
            verify(btn, "PrimaryButton should instantiate")
            verify(btn.enabled)

            const sec = createTemporaryObject(secondaryButtonComponent, host)
            verify(sec, "SecondaryButton should instantiate")

            const card = createTemporaryObject(actionCardComponent, host)
            verify(card, "ActionCard should instantiate")
            // ActionCard cards bind background radius to Theme.radius
            verify(card.background)
            compare(card.background.radius, Theme.radius)
            compare(card.background.border.width, Theme.highContrast ? 2 : 0)

            const div = createTemporaryObject(dividerComponent, host)
            verify(div, "Divider should instantiate")

            const fld = createTemporaryObject(fieldComponent, host)
            verify(fld, "Field should instantiate")

            const tog = createTemporaryObject(toggleComponent, host)
            verify(tog, "Toggle should instantiate")
        }

        // 3. Reduced Motion Compliance
        function test_reduced_motion_behavior() {
            Theme.reducedMotion = true
            compare(Theme.reducedMotion, true)

            const mark = createTemporaryObject(markComponent, host, {
                sending: true,
            })
            verify(mark)
            compare(mark.moving, false, "Mark should remain motionless when reducedMotion is true")
            compare(mark.offset, 0, "Offset should stay 0 when motionless")

            Theme.reducedMotion = false
            compare(Theme.reducedMotion, false)
            compare(mark.moving, true, "Mark should animate when reducedMotion is false")

            // Reset
            Theme.reducedMotion = true
            compare(mark.moving, false)
        }

        // 4. Contrast Requirements (WCAG AAA >= 7:1 checks on high contrast)
        function test_contrast_standards() {
            // Text ink on window background
            const crInk = contrastRatio(Theme.ink, Theme.background)
            verify(crInk >= 7.0, "Ink contrast on background must meet WCAG AAA (>= 7:1), got: " + crInk)

            // Monochrome mark colors
            compare(Theme.mark, Qt.color("#14161D"))
            compare(Theme.markOn, Qt.color("#FFFFFF"))
            const crMark = contrastRatio(Theme.markOn, Theme.mark)
            verify(crMark >= 7.0, "Monochrome ink mark must exceed WCAG AAA (>= 7:1), got: " + crMark)
        }
    }
}
