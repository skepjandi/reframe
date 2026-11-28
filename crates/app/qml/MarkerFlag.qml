import QtQuick

// A marker on the ruler: a flag whose pole is at `x`. Tapping it asks the host to seek there.
// Properties: label, color. Signal: activated(). The accessible name carries the label.
Interactive {
    id: root
    property string label: ""
    property color color: Theme.accent

    name: label !== "" ? "Marker " + label : "Marker"
    tip: label
    implicitWidth: Theme.touch ? Theme.hitMinTouch : 20
    implicitHeight: Theme.touch ? Theme.hitMinTouch : 20
    Accessible.role: Accessible.Button

    Icon {
        anchors.centerIn: parent
        name: "bookmark"
        size: Theme.iconSizeSmall
        color: root.selected ? Theme.text : root.color
    }
}
