import QtQuick
import QtQuick.Layouts

// What a brush can be used for on the selected layer, and how it paints.
// Properties: brush (the session's `graphic.brush`, null while none is open), look ({ size, softness, strength,
//   erase, color }), isPicture, isCutout (only its subject is shown), taking, kit (colours of the project).
// Signals: ran(action, args), lookPicked(look), takingToggled(bool).
ColumnLayout {
    id: root
    property var brush: null
    property var look: ({ size: 60, softness: 0.5, strength: 1, erase: false, color: "" })
    property bool isPicture: false
    property bool isCutout: false
    property bool taking: false
    property var kit: null
    signal ran(string action, var args)
    signal lookPicked(var look)
    signal takingToggled(bool on)
    spacing: Theme.space2
    readonly property string what: brush !== null ? brush.what : ""
    readonly property bool mask: what === "layer" || what === "part"
    readonly property bool repairs: what === "clone" || what === "heal"
    readonly property var titles: ({ layer: qsTr("Hide parts"), part: qsTr("Paint a part"), cutout: qsTr("Correct the cutout"),
                                     painting: qsTr("Paint"), clone: qsTr("Copy from another place"), heal: qsTr("Repair a spot") })
    function set(change) { lookPicked(Object.assign({}, look, change)) }

    RowLayout {
        Layout.fillWidth: true
        Txt { text: root.titles[root.what] || qsTr("Brush"); font.weight: Font.Medium; Layout.fillWidth: true; elide: Text.ElideRight }
        Btn {
            visible: root.brush !== null
            text: qsTr("Done")
            name: qsTr("Done with the brush")
            icon: "check"
            variant: "primary"
            onActivated: root.ran("close_brush", {})
        }
    }
    Flow {
        visible: root.brush === null
        Layout.fillWidth: true
        spacing: Theme.space1
        component Way: Btn {
            property string what
            text: root.titles[what]
            onActivated: root.ran("open_brush", { "for": what })
        }
        Way { what: "layer"; icon: "eraser" }
        Way { what: "part"; icon: "brush"; visible: root.isPicture }
        Way { what: "cutout"; icon: "scissors"; visible: root.isCutout }
        Way { what: "heal"; icon: "droplet"; visible: root.isPicture }
        Way { what: "clone"; icon: "copy"; visible: root.isPicture }
    }
    Segmented {
        visible: root.brush !== null && !root.repairs
        Layout.fillWidth: true
        name: qsTr("What a stroke does")
        model: root.what === "painting" ? [{ value: false, label: qsTr("Paint") }, { value: true, label: qsTr("Erase") }]
                                         : [{ value: false, label: qsTr("Show") }, { value: true, label: qsTr("Hide") }]
        selection: root.look.erase ? 1 : 0
        onPicked: (index, value) => root.set({ erase: value })
    }
    StackedSlider {
        visible: root.brush !== null
        Layout.fillWidth: true
        label: qsTr("Size")
        from: 1
        to: 500
        step: 1
        decimals: 0
        defaultValue: 60
        follows: root.look.size
        onMoved: v => root.set({ size: v })
    }
    StackedSlider {
        visible: root.brush !== null
        Layout.fillWidth: true
        label: qsTr("Softness")
        defaultValue: 0.5
        follows: root.look.softness
        onMoved: v => root.set({ softness: v })
    }
    StackedSlider {
        visible: root.brush !== null
        Layout.fillWidth: true
        label: qsTr("Strength")
        from: 0.05
        defaultValue: 1
        follows: root.look.strength
        onMoved: v => root.set({ strength: v })
    }
    RowLayout {
        visible: root.what === "painting"
        Layout.fillWidth: true
        Txt { text: qsTr("Colour"); Layout.fillWidth: true }
        ColorField { follows: root.look.color; kit: root.kit; onPicked: hex => root.set({ color: hex }) }
    }
    Btn {
        visible: root.repairs
        text: root.taking ? qsTr("Press where to copy from") : qsTr("Choose where to copy from")
        icon: "crosshair"
        variant: root.taking ? "primary" : "secondary"
        onActivated: root.takingToggled(!root.taking)
    }
    Txt {
        visible: root.what === "heal" && root.brush.source === null
        Layout.fillWidth: true
        wrapMode: Text.WordWrap
        muted: true
        small: true
        text: qsTr("Without a choice a fitting place nearby is found.")
    }
    Flow {
        visible: root.brush !== null
        Layout.fillWidth: true
        spacing: Theme.space1
        Btn { visible: root.mask; text: qsTr("Swap shown and hidden"); onActivated: root.ran("turn_brush_over", {}) }
        Btn {
            text: root.repairs ? qsTr("Remove all repairs") : root.what === "layer" ? qsTr("Show everything") : qsTr("Remove all strokes")
            enabled: root.brush !== null && root.brush.strokes > 0
            onActivated: root.ran("clear_brush", { full: root.what === "layer" })
        }
    }
}
