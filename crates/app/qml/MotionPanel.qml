import QtQuick
import QtQuick.Layouts

// How the selected parts of a graphic move. Pointing at a preset shows it on the player.
// Properties: graphic (the inspector's `graphic`), duration (of the clip, ticks), presets ({slot: [id]}).
// Signals: tried(preset or "", slot, part), added(preset, slot), changed(animation, set), removed(animation).
ScrollArea {
    id: root
    name: qsTr("Motion")
    property var graphic: null
    property real duration: 0
    property var presets: ({})
    property string slot: "in"
    property string pointedAt: ""
    signal tried(string preset, string slot, real part)
    signal added(string preset, string slot)
    signal changed(var animation, var set)
    signal removed(var animation)

    readonly property var slots: [{ value: "in", label: qsTr("In") }, { value: "out", label: qsTr("Out") },
                                  { value: "once", label: qsTr("Once") }, { value: "loop", label: qsTr("Loop") }]
    readonly property var own: graphic ? graphic.animations.filter(function (a) { return a.selected }) : []
    readonly property bool can: graphic !== null && graphic.nodes.length > 0

    onPointedAtChanged: {
        clock.part = 0
        if (pointedAt === "")
            tried("", slot, 0)
    }
    Component.onDestruction: tried("", slot, 0)
    Timer {
        id: clock
        property real part: 0
        running: root.pointedAt !== "" && !Theme.reducedMotion
        interval: 33
        repeat: true
        triggeredOnStart: true
        onTriggered: {
            root.tried(root.pointedAt, root.slot, Math.min(1, part))
            // a short rest at the end before it begins again
            part = part >= 1.4 ? 0 : part + 0.04
        }
    }

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.space2
        Txt {
            visible: !root.can
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            muted: true
            text: qsTr("Select something in the graphic to make it move.")
        }
        Repeater {
            model: root.own.length
            delegate: ColumnLayout {
                id: motion
                required property int index
                readonly property var item: root.own[index] || ({ id: 0, preset: "", slot: "in", name: "", duration: 0, delay: 0, strength: 1, ease: null })
                Layout.fillWidth: true
                spacing: Theme.space1
                RowLayout {
                    Layout.fillWidth: true
                    Txt {
                        text: Format.label(motion.item.preset) + ", " + root.slots.filter(function (s) { return s.value === motion.item.slot })[0].label.toLowerCase()
                              + (root.graphic && root.graphic.nodes.length > 1 ? " (" + motion.item.name + ")" : "")
                        elide: Text.ElideRight
                        font.weight: Font.Medium
                        Layout.fillWidth: true
                    }
                    IconBtn { icon: "trash"; name: qsTr("Remove %1").arg(Format.label(motion.item.preset)); onActivated: root.removed(motion.item.id) }
                }
                StackedSlider {
                    Layout.fillWidth: true
                    label: motion.item.slot === "loop" ? qsTr("One round") : qsTr("Length")
                    from: 0.05; to: Math.max(0.1, Math.min(10, Format.ticksToSeconds(root.duration))); step: 0.05; decimals: 2; suffix: " s"
                    defaultValue: 0.5
                    follows: Format.ticksToSeconds(motion.item.duration)
                    onMoved: v => root.changed(motion.item.id, { duration: Math.round(Format.secondsToTicks(v)) })
                }
                StackedSlider {
                    Layout.fillWidth: true
                    label: motion.item.slot === "out" ? qsTr("Over before the end") : qsTr("Begins after")
                    from: 0; to: Math.max(0.1, Format.ticksToSeconds(root.duration)); step: 0.05; decimals: 2; suffix: " s"
                    defaultValue: 0
                    follows: Format.ticksToSeconds(motion.item.delay)
                    onMoved: v => root.changed(motion.item.id, { delay: Math.round(Format.secondsToTicks(v)) })
                }
                StackedSlider {
                    Layout.fillWidth: true
                    label: qsTr("Strength")
                    from: 0; to: 3; step: 0.05; decimals: 2
                    defaultValue: 1
                    follows: motion.item.strength
                    onMoved: v => root.changed(motion.item.id, { strength: v })
                }
                Check {
                    id: ownCurve
                    text: qsTr("A curve of its own")
                    name: text
                    follows: motion.item.ease !== null
                    onToggled: on => root.changed(motion.item.id, { ease: on ? { cubic: { x1: 0.2, y1: 0, x2: 0, y2: 1 } } : null })
                }
                CurveEditor {
                    visible: motion.item.ease !== null
                    Layout.fillWidth: true
                    name: qsTr("How it speeds up and slows down")
                    minY: -0.5
                    maxY: 1.5
                    follows: motion.item.ease || [0.2, 0, 0, 1]
                    property var last: null
                    onEdited: values => last = values
                    onCommitted: if (last) root.changed(motion.item.id, { ease: { cubic: { x1: last[0], y1: last[1], x2: last[2], y2: last[3] } } })
                }
            }
        }
        Segmented {
            visible: root.can
            Layout.fillWidth: true
            name: qsTr("When it moves")
            model: root.slots
            selection: root.slots.map(function (s) { return s.value }).indexOf(root.slot)
            onPicked: (index, value) => root.slot = value
        }
        OptionGrid {
            visible: root.can
            Layout.fillWidth: true
            Layout.preferredHeight: Theme.rowTall * 6
            name: qsTr("Movements")
            icon: "wand-sparkles"
            model: (root.presets[root.slot] || []).map(function (id) { return { id: id, name: Format.label(id) } })
            onPointed: id => root.pointedAt = id
            onPicked: id => { root.pointedAt = ""; root.added(id, root.slot) }
        }
    }
}
