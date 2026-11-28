import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// A titled surface. Children go in the body below the header.
Rectangle {
    id: root
    property string title: ""
    default property alias body: bodyArea.data

    color: Theme.panel
    radius: Theme.radius
    border.width: 1
    border.color: Theme.border
    Accessible.role: Accessible.Pane
    Accessible.name: title

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Label {
            visible: root.title !== ""
            text: root.title
            color: Theme.muted
            font.pixelSize: Theme.fontSizeSmall
            font.weight: Font.Medium
            leftPadding: Theme.pad
            topPadding: Theme.gap
            bottomPadding: Theme.gap
            Layout.fillWidth: true
        }

        Item {
            id: bodyArea
            Layout.fillWidth: true
            Layout.fillHeight: true
        }
    }
}
