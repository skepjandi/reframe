import QtQuick
import QtQuick.Layouts

// Choosing a thing in the selected picture, and what becomes of it.
// Properties: pick (the session's `graphic.pick`, null while nothing is chosen), away.
// Signals: ran(action, args), awayToggled(bool).
ColumnLayout {
    id: root
    property var pick: null
    property bool away: false
    signal ran(string action, var args)
    signal awayToggled(bool on)
    spacing: Theme.space2
    readonly property string state_: pick !== null ? pick.state : ""

    RowLayout {
        Layout.fillWidth: true
        Txt { text: root.pick === null ? qsTr("In the picture") : qsTr("Choose a thing"); font.weight: Font.Medium; Layout.fillWidth: true; elide: Text.ElideRight }
        Btn {
            visible: root.pick === null
            text: qsTr("Choose")
            name: qsTr("Choose a thing in the picture")
            icon: "lasso-select"
            onActivated: root.ran("open_pick", {})
        }
        Btn {
            visible: root.pick === null
            text: qsTr("Take apart")
            name: qsTr("Turn the picture into text, shapes and what is left")
            icon: "layers"
            onActivated: root.ran("start_smart", { tool: "take_apart", look: true })
        }
        Btn {
            visible: root.pick !== null
            text: qsTr("Cancel")
            name: qsTr("Stop choosing")
            onActivated: root.ran("close_pick", {})
        }
    }
    Segmented {
        visible: root.pick !== null
        Layout.fillWidth: true
        name: qsTr("What a press says")
        model: [{ value: false, label: qsTr("Belongs to it") }, { value: true, label: qsTr("Does not") }]
        selection: root.away ? 1 : 0
        onPicked: (index, value) => root.awayToggled(value)
    }
    Progress {
        visible: root.state_ === "looking"
        Layout.fillWidth: true
        label: qsTr("Looking at the picture")
        indeterminate: true
    }
    Txt {
        visible: root.pick !== null && root.state_ !== "looking"
        Layout.fillWidth: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
        muted: true
        small: true
        text: root.state_ === "failed" ? Format.told(root.pick.error)
              : root.state_ === "nothing" ? qsTr("There is nothing at this place. Press somewhere else, or draw a frame around the thing.")
              : root.state_ === "found" ? qsTr("Press again to add more, or say what does not belong to it.")
              : qsTr("Press on a thing in the picture, or draw a frame around it.")
    }
    Flow {
        visible: root.state_ === "found"
        Layout.fillWidth: true
        spacing: Theme.space1
        Btn {
            text: qsTr("Make it a layer")
            icon: "layers"
            variant: "primary"
            onActivated: root.ran("use_pick", { as: "layer" })
        }
        Btn { text: qsTr("Hide it"); icon: "eye-off"; onActivated: root.ran("use_pick", { as: "hide" }) }
        Btn { text: qsTr("Keep only this"); icon: "scissors"; onActivated: root.ran("use_pick", { as: "keep" }) }
        Btn { text: qsTr("Fill it with a model"); icon: "sparkles"; onActivated: root.ran("use_pick", { as: "mark" }) }
        Btn { text: qsTr("Change its light and colour"); icon: "sun"; onActivated: root.ran("use_pick", { as: "part" }) }
    }
    Btn {
        visible: root.pick !== null && root.pick.points.length > 0
        text: qsTr("Take the last place back")
        icon: "undo-2"
        onActivated: root.ran("pick_back", {})
    }
}
