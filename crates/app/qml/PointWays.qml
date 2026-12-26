pragma Singleton
import QtQuick

// What can be done to the points of a path: for the menu on the picture and the buttons in the Draw panel.
QtObject {
    // `points` is the open path as the session publishes it.
    function of(points) {
        var some = points !== null && points.chosen > 0
        return [
            { how: "corner", icon: "triangle", label: qsTr("Corner"), enabled: some, checked: some && points.kind === "corner" },
            { how: "smooth", icon: "spline", label: qsTr("Smooth"), enabled: some, checked: some && points.kind === "smooth" },
            { how: "symmetric", icon: "move-horizontal", label: qsTr("Smooth, both sides alike"), enabled: some, checked: some && points.kind === "symmetric" },
            { how: "add", icon: "plus", label: qsTr("Add a point after this one"), enabled: some, checked: false },
            { how: "cut", icon: "scissors", label: qsTr("Cut the line here"), enabled: points !== null && points.chosen === 1, checked: false },
            { how: "join", icon: "link", label: qsTr("Join two ends"), enabled: points !== null && points.can_join, checked: false },
            { how: "close", icon: "circle", label: qsTr("Close the line"), enabled: points !== null && !points.closed, checked: false },
            { how: "reverse", icon: "arrow-left-right", label: qsTr("Turn the direction round"), enabled: points !== null, checked: false },
            { how: "simplify", icon: "wand-sparkles", label: qsTr("Fewer points"), enabled: points !== null && points.dots.length > 2, checked: false },
            { how: "delete", icon: "trash", label: qsTr("Delete the points"), enabled: some, checked: false }
        ]
    }
}
