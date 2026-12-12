// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtTest
import app.totaldrop

// The Beam Drop mark (ADR 0030): resting geometry, Beam Pulse transfer
// animation, Done state unification, reduced-motion compliance, and
// Monochrome Ink colours.
Item {
    id: host
    width: 200
    height: 200

    Component {
        id: markComponent
        Mark {}
    }

    TestCase {
        id: tc
        name: "Mark"
        when: windowShown

        function init() {
            failOnWarning(/.*/)
            Theme.reducedMotion = true
        }

        function cleanup() {
            Theme.reducedMotion = true
        }

        function test_defaults_and_accessible_name() {
            const mark = createTemporaryObject(markComponent, host)
            verify(mark)
            compare(mark.width, 96)
            compare(mark.height, 96)
            fuzzyCompare(mark.unit, 96 / 112, 1e-6)
            compare(mark.sending, false)
            compare(mark.done, false)
            compare(mark.moving, false)
            compare(mark.offset, 0)
            compare(mark.Accessible.name, "TotalDrop")
            compare(Theme.mark, Qt.color("#14161D"))
            compare(Theme.markOn, Qt.color("#FFFFFF"))

            const upper = findChild(mark, "upperHalf")
            const lower = findChild(mark, "lowerHalf")
            const doneShape = findChild(mark, "doneMark")
            verify(upper)
            verify(lower)
            verify(doneShape)
            compare(upper.visible, true)
            compare(lower.visible, true)
            compare(doneShape.visible, false)
        }

        function test_reduced_motion_stays_still() {
            Theme.reducedMotion = true
            const mark = createTemporaryObject(markComponent, host, {
                size: 140,
                sending: true,
            })
            verify(mark)
            compare(mark.moving, false)
            compare(mark.offset, 0)
        }

        function test_beam_pulse_and_done_unification() {
            Theme.reducedMotion = false
            const mark = createTemporaryObject(markComponent, host, {
                size: 140,
                sending: true,
            })
            verify(mark)
            const upper = findChild(mark, "upperHalf")
            const lower = findChild(mark, "lowerHalf")
            const doneShape = findChild(mark, "doneMark")
            verify(upper && lower && doneShape)

            compare(mark.moving, true)
            compare(upper.visible, true)
            compare(lower.visible, true)
            compare(doneShape.visible, false)
            tryVerify(() => mark.offset > 0, 2000)

            // Switching to done unites the halves, shows the check, and stops motion.
            mark.done = true
            compare(mark.moving, false)
            compare(mark.offset, 0)
            compare(upper.visible, false)
            compare(lower.visible, false)
            compare(doneShape.visible, true)
        }
    }
}
