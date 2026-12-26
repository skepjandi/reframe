import QtQuick

// A tall list row for touch: a leading icon tile, a title with an optional subtitle and a trailing
// chevron (or a check when `checked`). Used by the phone's tool panels and sheets.
// Properties: icon, title, subtitle, danger, checked, chevron. Signal: activated().
Interactive {
    id: root
    property string icon: ""
    property string title: ""
    property string subtitle: ""
    property bool danger: false
    property bool checked: false
    property bool chevron: true

    name: title
    implicitHeight: Math.max(Theme.touch ? Theme.rowTall : Theme.controlProminent + Theme.space1,
                             content.implicitHeight + 2 * Theme.space2)
    implicitWidth: 320
    Accessible.role: Accessible.Button

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: root.stateLayer
    }
    Rectangle {
        id: tile
        visible: root.icon !== ""
        x: Theme.space2
        anchors.verticalCenter: parent.verticalCenter
        width: Theme.touch ? Theme.controlProminent : Theme.controlHeight
        height: width
        radius: Theme.radiusSmall
        color: Theme.raised
        border.width: Theme.borderWidth
        border.color: root.danger ? Theme.danger : Theme.border
        Icon {
            anchors.centerIn: parent
            name: root.icon
            color: root.danger ? Theme.danger : Theme.text
        }
    }
    Column {
        id: content
        anchors.left: tile.visible ? tile.right : parent.left
        anchors.leftMargin: Theme.space3
        anchors.right: trailing.left
        anchors.rightMargin: Theme.space2
        anchors.verticalCenter: parent.verticalCenter
        Txt {
            width: parent.width
            text: root.title
            color: root.danger ? Theme.danger : Theme.text
            font.weight: Font.Medium
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            visible: root.subtitle !== ""
            width: parent.width
            text: root.subtitle
            muted: true
            small: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    Item {
        id: trailing
        width: Theme.iconSize + Theme.space3
        height: parent.height
        anchors.right: parent.right
        Icon {
            anchors.centerIn: parent
            visible: root.checked || root.chevron
            name: root.checked ? "check" : "chevron-right"
            color: root.checked ? Theme.accent : Theme.muted
        }
    }
}
