import QtQuick
import QtQuick.Layouts

// A TabStrip over a stack of pages: children become the pages, one per tab, in order.
// Properties: model (as TabStrip), current. Signal: picked(int).
ColumnLayout {
    id: root
    property alias model: strip.model
    property alias current: strip.current
    property string name: qsTr("Tabs")
    default property alias pages: stack.data
    signal picked(int index)

    spacing: Theme.gap
    TabStrip {
        id: strip
        name: root.name
        Layout.fillWidth: true
        onPicked: index => root.picked(index)
    }
    StackLayout {
        id: stack
        currentIndex: strip.current
        Layout.fillWidth: true
        Layout.fillHeight: true
    }
}
