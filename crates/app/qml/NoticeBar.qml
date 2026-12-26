import QtQuick
import QtQuick.Layouts

// One line that says what is waiting for the user, with the buttons that answer it (default property).
// It stays until it is answered. In a narrow place the buttons go below the text.
Rectangle {
    id: root
    property string text: ""
    default property alias actions: buttons.data

    implicitHeight: content.implicitHeight + 2 * Theme.space1
    radius: Theme.radiusSmall
    color: Theme.raised
    border.width: Theme.borderWidth
    border.color: Theme.outline
    Accessible.role: Accessible.AlertMessage
    Accessible.name: text

    GridLayout {
        id: content
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: Theme.space3
        anchors.rightMargin: Theme.space1
        anchors.verticalCenter: parent.verticalCenter
        columnSpacing: Theme.space2
        rowSpacing: Theme.space1
        columns: Theme.phone ? 1 : 2
        Txt {
            Layout.fillWidth: true
            text: root.text
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Row {
            id: buttons
            Layout.alignment: Qt.AlignRight
            spacing: Theme.space1
        }
    }
}
