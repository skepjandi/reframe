import QtQuick
import QtQuick.Controls

// What the window's own frame would do, over everything else in the window: its buttons, moving it
// while a dialog covers the top bar, and on Linux the border and the edges to resize by.
// Properties: nativeButtons (macOS: the room the system's buttons need, and the height of a bar they are in
//   the middle of), maximizeHovered and maximizeRect (see WindowButtons).
Item {
    id: root
    // An item over the whole window would keep the wheel from every dialog and menu under it, so this one
    // has no height and only its parts are above them.
    readonly property real _height: parent ? parent.height : 0
    property size nativeButtons: Qt.size(0, 0)
    property alias maximizeHovered: buttons.maximizeHovered
    property alias maximizeRect: buttons.maximizeRect
    readonly property int _visibility: Window.window ? Window.window.visibility : Window.Windowed
    readonly property bool _resizable: WindowChrome.frameless && _visibility === Window.Windowed

    // dialogs and their scrim are in the overlay, and a window can be moved and closed under a dialog
    parent: Overlay.overlay ? Overlay.overlay.parent : null
    width: parent ? parent.width : 0
    height: 0
    z: Overlay.overlay ? Overlay.overlay.z + 1 : 0

    Binding { target: WindowChrome; property: "fullScreen"; value: root._visibility === Window.FullScreen }
    Binding { target: WindowChrome; property: "nativeButtons"; value: root.nativeButtons }

    MouseArea {  // a dialog closes when one clicks beside it, but the title bar is not beside it
        visible: WindowChrome.dialogs > 0
        width: parent.width
        height: WindowChrome.height
    }
    WindowDragArea {
        visible: Theme.phone || WindowChrome.dialogs > 0
        width: parent.width
        height: WindowChrome.height
    }
    WindowButtons {
        id: buttons
        visible: WindowChrome.shown && WindowChrome.drawsButtons
        x: parent.width - width
        height: WindowChrome.height
    }
    component Line: Rectangle {
        visible: root._resizable
        width: root.width
        height: Theme.borderWidth
        color: Theme.border
    }
    Line {}
    Line { y: root._height - height }
    Line { width: Theme.borderWidth; height: root._height }
    Line { x: root.width - width; width: Theme.borderWidth; height: root._height }
    Repeater {
        model: root._resizable ? [
            { edges: Qt.TopEdge, shape: Qt.SizeVerCursor },
            { edges: Qt.BottomEdge, shape: Qt.SizeVerCursor },
            { edges: Qt.LeftEdge, shape: Qt.SizeHorCursor },
            { edges: Qt.RightEdge, shape: Qt.SizeHorCursor },
            { edges: Qt.TopEdge | Qt.LeftEdge, shape: Qt.SizeFDiagCursor },
            { edges: Qt.BottomEdge | Qt.RightEdge, shape: Qt.SizeFDiagCursor },
            { edges: Qt.TopEdge | Qt.RightEdge, shape: Qt.SizeBDiagCursor },
            { edges: Qt.BottomEdge | Qt.LeftEdge, shape: Qt.SizeBDiagCursor }
        ] : []
        MouseArea {
            required property var modelData
            readonly property int edges: modelData.edges
            readonly property bool _corner: (edges & (Qt.LeftEdge | Qt.RightEdge)) && (edges & (Qt.TopEdge | Qt.BottomEdge))
            readonly property real _thickness: _corner ? Theme.space3 : Theme.space1
            x: edges & Qt.RightEdge ? root.width - width : 0
            y: edges & Qt.BottomEdge ? root._height - height : 0
            width: edges & (Qt.LeftEdge | Qt.RightEdge) ? _thickness : root.width
            height: edges & (Qt.TopEdge | Qt.BottomEdge) ? _thickness : root._height
            cursorShape: modelData.shape
            onPressed: root.Window.window.startSystemResize(edges)
        }
    }
}
