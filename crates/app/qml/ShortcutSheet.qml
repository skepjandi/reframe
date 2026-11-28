import QtQuick
import QtQuick.Layouts

// The keyboard shortcut sheet: a dialog listing every shortcut by group. `groups` is an array of
// {title, items: [{label, keys}]} where keys is "Ctrl+B" style text. Open with open(); Esc closes.
// Properties: groups. It uses the Modal dialog, so focus is trapped while it is open.
Modal {
    id: root
    property var groups: [
        { title: "Playback", items: [{ label: "Play / pause", keys: "Space" },
                                      { label: "Previous / next frame", keys: "Left" },
                                      { label: "Jump 10 frames", keys: "Shift+Left" },
                                      { label: "Go to start / end", keys: "Home" }] },
        { title: "Editing", items: [{ label: "Split at playhead", keys: "Ctrl+B" },
                                     { label: "Trim start to playhead", keys: "[" },
                                     { label: "Trim end to playhead", keys: "]" },
                                     { label: "Delete", keys: "Delete" },
                                     { label: "Undo", keys: "Ctrl+Z" },
                                     { label: "Redo", keys: "Ctrl+Shift+Z" }] },
        { title: "Timeline", items: [{ label: "Select all", keys: "Ctrl+A" },
                                      { label: "Zoom in / out", keys: "+" },
                                      { label: "Add marker", keys: "M" },
                                      { label: "Nudge selection", keys: "Alt+Left" }] }
    ]
    title: "Keyboard shortcuts"
    acceptText: "Close"
    rejectText: ""

    ScrollArea {
        implicitHeight: Math.min(360, column.implicitHeight)
        anchors.left: parent.left
        anchors.right: parent.right
        name: "Shortcut list"
        Column {
            id: column
            width: parent.width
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
                            required property var modelData
                            width: group.width
                            height: Theme.row
                            Accessible.role: Accessible.ListItem
                            Accessible.name: modelData.label + ", " + modelData.keys
                            Txt {
                                text: parent.modelData.label
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                Accessible.ignored: true
                            }
                            ShortcutHint {
                                keys: parent.modelData.keys
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }
                    }
                }
            }
        }
    }
}
