import QtQuick
import QtQuick.Controls

// A colour property: a swatch that opens the colour picker beside it.
// Properties: name, follows (the host's "#rrggbb[aa]", with a role of the brand kit after it or not),
// The colours of the project and taking one from the picture come from `Colors`.
// alphaEnabled, kit (the colours of the brand kit by role, or null). Signal: picked(string hex); one of
// the kit comes with its role, and then follows the kit.
Item {
    id: root
    property string name: qsTr("Colour")
    property string follows: Format.hex(Theme.text)
    property bool alphaEnabled: true
    property var kit: null
    readonly property string _role: String(follows).split(" ")[1] || ""
    signal picked(string hex)
    readonly property color _shown: Format.projectColor(follows, Theme.text)

    implicitWidth: swatch.implicitWidth
    implicitHeight: Math.max(Theme.controlHeight, swatch.implicitHeight)

    ColorSwatch {
        id: swatch
        anchors.verticalCenter: parent.verticalCenter
        value: root._shown
        name: root.name + " " + Format.hex(root._shown)
        onActivated: popup.open()
    }
    Popup {
        id: popup
        parent: Overlay.overlay
        width: Math.min(Theme.space6 * 9, parent ? parent.width - 2 * Theme.space4 : 0)
        padding: Theme.space3
        margins: Theme.space2
        focus: true
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
        property var used: []
        onAboutToShow: {
            used = Colors.used().map(hex => Format.projectColor(hex, Theme.text))
            var at = swatch.mapToItem(parent, 0, swatch.height + Theme.space1)
            x = at.x
            y = at.y
        }
        background: Rectangle {
            color: Theme.overlay
            radius: Theme.radius
            border.width: Theme.borderWidth
            border.color: Theme.border
        }
        contentItem: Column {
            spacing: Theme.space2
            Flow {
                visible: root.kit !== null
                width: parent.width
                spacing: Theme.space1
                Repeater {
                    model: root.kit !== null ? Object.keys(root.kit) : []
                    delegate: ColorSwatch {
                        required property string modelData
                        value: Format.projectColor(root.kit[modelData], Theme.text)
                        name: qsTr("Brand %1").arg(modelData)
                        selected: root._role === modelData
                        onActivated: root.picked(root.kit[modelData] + " " + modelData)
                    }
                }
            }
            ColorPicker {
                width: parent.width
                follows: root._shown
                alphaEnabled: root.alphaEnabled
                swatches: popup.used
                eyedropper: Colors.pickable
                onEyedropperRequested: {
                    popup.close()
                    Colors.ask(hex => root.picked(root.alphaEnabled ? hex : hex.slice(0, 7)))
                }
                onPicked: color => root.picked(root.alphaEnabled ? Format.hexAlpha(color) : Format.hex(color))
            }
        }
    }
}
