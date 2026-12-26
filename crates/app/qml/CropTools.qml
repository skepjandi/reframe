import QtQuick
import QtQuick.Layouts

// What is done to a photo while it is cropped: its shape, turning, mirroring and straightening.
// Properties: crop (the session's `graphic.crop`, null while nothing is cropped), ratio (0: any shape),
//   original (width by height of the file), levelling. Signals: opened(), done(), ratioPicked(ratio),
//   ran(action, args), levellingToggled(bool).
ColumnLayout {
    id: root
    property var crop: null
    property real ratio: 0
    property real original: 0
    property bool levelling: false
    signal opened
    signal done
    signal ratioPicked(real ratio)
    signal ran(string action, var args)
    signal levellingToggled(bool on)
    spacing: Theme.space2
    readonly property var shapes: [
        { value: 0, label: qsTr("Any shape") },
        { value: original, label: qsTr("As the photo") },
        { value: 1, label: "1:1" },
        { value: 4 / 5, label: "4:5" },
        { value: 5 / 4, label: "5:4" },
        { value: 3 / 2, label: "3:2" },
        { value: 2 / 3, label: "2:3" },
        { value: 16 / 9, label: "16:9" },
        { value: 9 / 16, label: "9:16" }
    ].filter(function (shape, index) { return index !== 1 || shape.value > 0 })

    RowLayout {
        Layout.fillWidth: true
        Txt { text: qsTr("Photo"); font.weight: Font.Medium; Layout.fillWidth: true }
        Btn {
            text: root.crop !== null ? qsTr("Done") : qsTr("Crop and straighten")
            name: root.crop !== null ? qsTr("Done with cropping") : text
            icon: root.crop !== null ? "check" : "crop"
            variant: root.crop !== null ? "primary" : "secondary"
            onActivated: root.crop !== null ? root.done() : root.opened()
        }
    }
    Dropdown {
        visible: root.crop !== null
        Layout.fillWidth: true
        name: qsTr("Shape of the crop")
        model: root.shapes
        selection: Math.max(0, root.shapes.findIndex(function (shape) { return Math.abs(shape.value - root.ratio) < 1e-6 }))
        onPicked: (index, value) => root.ratioPicked(Number(value))
    }
    Flow {
        visible: root.crop !== null
        Layout.fillWidth: true
        spacing: Theme.space1
        component Way: IconBtn { size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight }
        Way { icon: "rotate-ccw"; name: qsTr("Turn to the left"); onActivated: root.ran("turn_photo", { left: true }) }
        Way { icon: "rotate-cw"; name: qsTr("Turn to the right"); onActivated: root.ran("turn_photo", {}) }
        Way { icon: "move-horizontal"; name: qsTr("Mirror across"); onActivated: root.ran("flip_photo", {}) }
        Way { icon: "move-vertical"; name: qsTr("Mirror upside down"); onActivated: root.ran("flip_photo", { down: true }) }
        Way {
            icon: "minus"
            name: qsTr("Draw a line that should be level")
            checkable: true
            follows: root.levelling
            onToggled: on => root.levellingToggled(on)
        }
    }
    StackedSlider {
        visible: root.crop !== null
        Layout.fillWidth: true
        label: qsTr("Straighten")
        from: -45
        to: 45
        step: 0.1
        decimals: 1
        suffix: "°"
        follows: root.crop !== null ? root.crop.straighten : 0
        onMoved: v => root.ran("level_photo", { degrees: v })
    }
}
