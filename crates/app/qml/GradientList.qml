import QtQuick
import QtQuick.Layouts

// The colours of a gradient as a list: colour, place, take away; and one more.
// Properties: gradient (one of the session's `graphic.gradients`), kit. Signal: edited(args) with the
// arguments of `edit_gradient` besides the path.
ColumnLayout {
    id: root
    property var gradient: null
    property var kit: null
    readonly property var stops: gradient ? gradient.stops : []
    signal edited(var args)
    spacing: Theme.space1

    // In the largest gap.
    function room() {
        var best = 0.5, gap = 0
        for (var i = 1; i < stops.length; i++) {
            if (stops[i].at - stops[i - 1].at > gap) {
                gap = stops[i].at - stops[i - 1].at
                best = (stops[i].at + stops[i - 1].at) / 2
            }
        }
        return best
    }
    Repeater {
        model: root.stops.length
        delegate: RowLayout {
            id: row
            required property int index
            readonly property var stop: root.stops[index] || ({ at: 0, color: "" })
            Layout.fillWidth: true
            spacing: Theme.space2
            ColorField {
                name: qsTr("Colour %1 of the gradient").arg(row.index + 1)
                follows: row.stop.color
                kit: root.kit
                onPicked: hex => root.edited({ how: "color", index: row.index, color: hex })
            }
            Field {
                Layout.fillWidth: true
                name: qsTr("Place of colour %1, in percent").arg(row.index + 1)
                mono: true
                follows: String(Math.round(row.stop.at * 1000) / 10)
                onCommitted: text => {
                    var share = Number(text.replace(",", ".").replace("%", ""))
                    if (isFinite(share))
                        root.edited({ how: "stop", index: row.index, at: share / 100 })
                }
            }
            Txt { text: "%"; muted: true }
            IconBtn {
                icon: "trash"
                name: qsTr("Take colour %1 away").arg(row.index + 1)
                size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
                enabled: root.stops.length > 2
                onActivated: root.edited({ how: "remove", index: row.index })
            }
        }
    }
    Btn {
        text: qsTr("Add a colour")
        icon: "plus"
        enabled: root.stops.length < 16
        onActivated: root.edited({ how: "add", at: root.room() })
    }
}
