import QtQuick

// A pill: a filter/tag that can be selected and optionally removed. Properties: text, icon,
// selected, removable. Signals: activated(), removed().
Interactive {
    id: root
    property string text: ""
    property string icon: ""
    property bool removable: false
    signal removed

    name: text
    excluded: removeButton
    implicitHeight: Theme.touch ? Theme.hitMinTouch : Theme.controlCompact
    implicitWidth: row.implicitWidth + 2 * Theme.space3
    Accessible.role: Accessible.Button
    Accessible.checkable: true
    Accessible.checked: selected
    Keys.onDeletePressed: if (removable) removed()

    Rectangle {
        anchors.fill: parent
        radius: height / 2
        color: root.selected ? Theme.selectedFill : root.stateLayer
        border.width: root.selected ? 0 : Theme.borderWidth
        border.color: root.selected ? Theme.transparent : Theme.outline
    }
    Row {
        id: row
        anchors.centerIn: parent
        spacing: Theme.space1 + 2
        Icon {
            visible: root.icon !== ""
            name: root.icon
            size: Theme.iconSizeSmall
            color: root.selected ? Theme.accent : Theme.text
            anchors.verticalCenter: parent.verticalCenter
        }
        Txt {
            text: root.text
            small: !Theme.touch
            anchors.verticalCenter: parent.verticalCenter
        }
        Interactive {
            id: removeButton
            visible: root.removable
            name: qsTr("Remove %1").arg(root.text)
            width: Theme.touch ? Theme.hitMinTouch : 20
            height: width
            activeFocusOnTab: false
            anchors.verticalCenter: parent.verticalCenter
            onActivated: root.removed()
            Icon {
                anchors.centerIn: parent
                name: "x"
                size: Theme.iconSizeSmall
                color: Theme.muted
            }
        }
    }
}
