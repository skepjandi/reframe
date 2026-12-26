import QtQuick

// A calm placeholder for an empty panel: icon, title, hint and action buttons (default property).
// In a space too short for all of it, the icon and then the hint give way; the title and the actions
// stay. Properties: icon, title, hint, actions (children are laid out in a row below the text).
Item {
    id: root
    property string icon: "folder-open"
    property string title: ""
    property string hint: ""
    default property alias actions: actionRow.data

    implicitWidth: 280
    implicitHeight: _full
    // the height with everything shown, whatever is hidden now
    readonly property real _full: badge.height + heading.implicitHeight + (hint !== "" ? hintText.implicitHeight : 0)
            + actionRow.implicitHeight + 3 * Theme.gap
    readonly property bool _tight: height > 0 && height < _full
    readonly property bool _tighter: _tight && height < _full - badge.height - Theme.gap
    Accessible.role: Accessible.Grouping
    Accessible.ignored: Covered.hides(root)
    Accessible.name: title + ". " + hint

    Column {
        id: col
        anchors.centerIn: parent
        width: Math.min(parent.width - 2 * Theme.space4, 320)
        spacing: Theme.gap
        Rectangle {
            id: badge
            visible: !root._tight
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
            id: heading
            text: root.title
            font.weight: Font.DemiBold
            font.pixelSize: Theme.fontSizeTitle
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
        }
        Txt {
            id: hintText
            visible: root.hint !== "" && !root._tighter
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
