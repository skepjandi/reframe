import QtQuick

// A calm placeholder for an empty panel: icon, title, hint and action buttons (default property).
// Properties: icon, title, hint, actions (children are laid out in a row below the text).
Item {
    id: root
    property string icon: "folder-open"
    property string title: ""
    property string hint: ""
    default property alias actions: actionRow.data

    implicitWidth: 280
    implicitHeight: col.implicitHeight
    Accessible.role: Accessible.Grouping
    Accessible.name: title + ". " + hint

    Column {
        id: col
        anchors.centerIn: parent
        width: Math.min(parent.width - 2 * Theme.space4, 320)
        spacing: Theme.gap
        Rectangle {
            width: Theme.iconSizeLarge + Theme.space4
            height: width
            radius: width / 2
            color: Theme.raised
            border.width: Theme.borderWidth
            border.color: Theme.border
            anchors.horizontalCenter: parent.horizontalCenter
            Icon {
                anchors.centerIn: parent
                name: root.icon
                size: Theme.iconSizeLarge
                color: Theme.muted
            }
        }
        Txt {
            text: root.title
            font.weight: Font.DemiBold
            font.pixelSize: Theme.fontSizeTitle
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
        }
        Txt {
            visible: root.hint !== ""
            text: root.hint
            muted: true
            width: parent.width
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            horizontalAlignment: Text.AlignHCenter
        }
        Row {
            id: actionRow
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: Theme.gap
        }
    }
}
