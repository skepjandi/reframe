import QtQuick

// Minimize, maximize or restore, and close, where the app draws them (WindowChrome.drawsButtons).
// Properties: maximizeHovered (on Windows the system owns the pointer over the maximize button, to
//   offer its window layouts, and tells us), maximizeRect (read-only: where that button is).
Row {
    id: root
    property bool maximizeHovered: false
    readonly property rect maximizeRect: Qt.rect(x + Theme.windowButtonWidth, y, Theme.windowButtonWidth, height)
    readonly property var _window: Window.window
    readonly property bool _maximized: _window !== null && _window.visibility === Window.Maximized
    LayoutMirroring.enabled: false

    Repeater {
        model: [
            { id: "minimize", icon: "minus", name: qsTr("Minimize window") },
            { id: "maximize", icon: root._maximized ? "copy" : "square", name: root._maximized ? qsTr("Restore window") : qsTr("Maximize window") },
            { id: "close", icon: "x", name: qsTr("Close window") }
        ]
        Interactive {
            id: button
            required property var modelData
            readonly property bool closes: modelData.id === "close"
            readonly property bool lit: hovered || (modelData.id === "maximize" && root.maximizeHovered)
            name: modelData.name
            tip: name
            width: Theme.windowButtonWidth
            height: root.height
            // like the system's own: not in the tab order, and a click leaves the focus where it is
            activeFocusOnTab: false
            function focusFromPointer() {}
            onActivated: {
                if (closes)
                    root._window.close()
                else if (modelData.id === "maximize")
                    WindowChrome.toggleMaximized(root._window)
                else
                    root._window.showMinimized()
            }
            Rectangle {
                anchors.fill: parent
                color: button.closes && button.lit ? Theme.danger : button.pressed ? Theme.pressedFill
                     : button.lit ? Theme.hover : Theme.transparent
            }
            Icon {
                anchors.centerIn: parent
                name: button.modelData.icon
                size: Theme.iconSizeSmall
                color: button.closes && button.lit ? Theme.textOnAccent
                     : root._window !== null && root._window.active ? Theme.text : Theme.muted
            }
        }
    }
}
