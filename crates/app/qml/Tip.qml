import QtQuick
import QtQuick.Controls

// A tooltip popup under `target` after Theme.tooltipDelay of continuous `wanted`. Desktop only:
// touch has no hover, the accessible name carries the text there.
Popup {
    id: root
    property Item target: parent
    property string text: ""
    property bool wanted: false

    parent: target
    x: target ? (target.width - width) / 2 : 0
    y: target ? target.height + Theme.space1 : 0
    margins: Theme.space1
    padding: Theme.space1 + 2
    closePolicy: Popup.NoAutoClose
    focus: false
    modal: false
    enter: null
    exit: null
    onWantedChanged: if (!wanted) close()

    Timer {
        interval: Theme.tooltipDelay
        running: root.wanted && root.text !== "" && !Theme.touch
        onTriggered: root.open()
    }

    background: Rectangle {
        color: Theme.overlay
        radius: Theme.radiusSmall
        border.width: Theme.borderWidth
        border.color: Theme.border
    }
    contentItem: Txt {
        text: root.text
        small: true
        elide: Text.ElideNone
    }
}
