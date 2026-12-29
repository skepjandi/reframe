import QtQuick
import QtQuick.Layouts

// The keyboard shortcut sheet: the actions the session publishes (`groups`, each item
// {id, label, keys, custom}), with capture-to-rebind on the desktop. A row's keyboard button
// listens for the next key press and emits rebindRequested(action, keys) — Esc cancels — and the
// host runs the rebind action, so the sheet itself holds no keymap logic. resetRequested puts
// every action back on its default keys. A phone has no hardware keyboard to rebind: the sheet
// stays a reference list.
Modal {
    id: root
    property var groups: []
    property string conflictWarning: ""
    // the id of the action whose key is being captured, "" when not listening
    property string capture: ""
    signal rebindRequested(string action, string keys)
    signal resetRequested
    title: qsTr("Keyboard shortcuts")
    acceptText: qsTr("Close")
    rejectText: ""
    onAboutToShow: capture = ""

    function labelOf(id) {
        for (var g = 0; g < groups.length; g++)
            for (var i = 0; i < groups[g].items.length; i++)
                if (groups[g].items[i].id === id)
                    return groups[g].items[i].label
        return ""
    }

    Column {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: Theme.space4
        spacing: Theme.space3
        Txt {
            width: parent.width
            visible: root.conflictWarning !== ""
            text: root.conflictWarning
            color: Theme.danger
            wrapMode: Text.Wrap
            Accessible.role: Accessible.StaticText
        }

        // the capture bar: which action is listening, and that Esc cancels
        FocusScope {
            id: capturePad
            visible: root.capture !== ""
            onVisibleChanged: if (!visible) focus = false // or Escape would never reach the sheet again
            width: parent.width
            height: visible ? Theme.controlHeight : 0
            Accessible.role: Accessible.StaticText
            Accessible.name: qsTr("Press keys for %1, Escape cancels").arg(root.labelOf(root.capture))
            Keys.onPressed: event => {
                event.accepted = true
                if (event.key === Qt.Key_Escape) {
                    root.capture = ""
                    return
                }
                var keys = KeyMatch.sequence(event.key, event.modifiers)
                if (keys === "")
                    return
                var action = root.capture
                root.capture = ""
                root.rebindRequested(action, keys)
            }
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusSmall
                color: Theme.field
                border.width: Theme.borderWidth
                border.color: Theme.accent
                Txt {
                    anchors.centerIn: parent
                    text: qsTr("Press keys for “%1”").arg(root.labelOf(root.capture))
                    Accessible.ignored: true
                }
            }
        }

        ScrollArea {
            implicitHeight: Math.min(Theme.rowTall * 6, column.implicitHeight)
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.rightMargin: Theme.phone ? 0 : -Theme.space3 // the lane of its bar
            name: qsTr("Shortcut list")
            visible: root.capture === ""
            Column {
                id: column
                width: parent.width - (Theme.phone ? 0 : Theme.space3)
                spacing: Theme.space3
                Repeater {
                    model: root.groups
                    delegate: Column {
                        id: group
                        required property var modelData
                        width: column.width
                        spacing: Theme.space1
                        Txt {
                            text: group.modelData.title
                            small: true
                            muted: true
                            font.weight: Font.Medium
                        }
                        Repeater {
                            model: group.modelData.items
                            delegate: Item {
                                id: row
                                required property var modelData
                                width: group.width
                                height: Theme.row
                                Accessible.role: Accessible.ListItem
                                Accessible.name: row.modelData.label + ", "
                                                 + (row.modelData.keys.length
                                                    ? row.modelData.keys.map(k => KeyMatch.caps(k).join(" " + qsTr("plus") + " ")).join(" " + qsTr("or") + " ")
                                                    : qsTr("Unassigned"))
                                Txt {
                                    text: row.modelData.label
                                    anchors.left: parent.left
                                    anchors.verticalCenter: parent.verticalCenter
                                    Accessible.ignored: true
                                }
                                RowLayout {
                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: Theme.space1
                                    Txt {
                                        visible: row.modelData.keys.length === 0
                                        text: qsTr("Unassigned")
                                        muted: true
                                        Layout.alignment: Qt.AlignVCenter
                                    }
                                    Repeater {
                                        model: row.modelData.keys
                                        delegate: Row {
                                            id: way
                                            required property int index
                                            required property string modelData
                                            spacing: Theme.space1
                                            Layout.alignment: Qt.AlignVCenter
                                            Txt {
                                                visible: way.index > 0
                                                text: "or"
                                                small: true
                                                muted: true
                                                anchors.verticalCenter: parent.verticalCenter
                                                Accessible.ignored: true
                                            }
                                            ShortcutHint { keys: way.modelData }
                                        }
                                    }
                                    Badge {
                                        Layout.alignment: Qt.AlignVCenter
                                        text: qsTr("Custom")
                                        visible: row.modelData.custom
                                    }
                                    IconBtn {
                                        Layout.alignment: Qt.AlignVCenter
                                        icon: "keyboard"
                                        name: qsTr("Rebind %1").arg(row.modelData.label)
                                        size: Theme.iconSize + Theme.space2
                                        visible: !Theme.phone
                                        onActivated: {
                                            root.capture = row.modelData.id
                                            // the list below hides when capture starts and hands focus back; claim it after that
                                            Qt.callLater(capturePad.forceActiveFocus)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        Btn {
            visible: !Theme.phone
            width: parent.width
            text: qsTr("Reset all to defaults")
            icon: "rotate-ccw"
            onActivated: root.resetRequested()
        }
    }
}
