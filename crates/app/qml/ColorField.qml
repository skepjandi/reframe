import QtQuick
import QtQuick.Controls

// A colour property: a swatch that opens the colour picker beside it.
// Properties: name, follows (the host's "#rrggbb[aa]"), alphaEnabled. Signal: picked(string hex).
Item {
    id: root
    property string name: "Colour"
    property string follows: Format.hex(Theme.text)
    property bool alphaEnabled: true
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
        onAboutToShow: {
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
        contentItem: ColorPicker {
            follows: root._shown
            alphaEnabled: root.alphaEnabled
            onPicked: color => root.picked(root.alphaEnabled ? Format.hexAlpha(color) : Format.hex(color))
        }
    }
}
