import QtQuick

// Moves the window like a title bar: drag it, or double-click it to maximize and restore.
// Properties: controls (an item in front of this one whose buttons keep their own clicks and drags).
Item {
    id: root
    property Item controls: null

    function _free(point) {
        if (controls === null)
            return true
        var p = controls.mapFromItem(root, point.x, point.y)
        return !(controls.childAt(p.x, p.y) instanceof FocusScope)
    }
    DragHandler {
        target: null
        onActiveChanged: if (active && root._free(centroid.pressPosition)) root.Window.window.startSystemMove()
    }
    TapHandler {
        onDoubleTapped: eventPoint => {
            if (root._free(eventPoint.position))
                WindowChrome.toggleMaximized(root.Window.window)
        }
    }
}
