import QtQuick
import QtQuick.Layouts

// The levels and colours of the picture in the player as a diagram: waveform, vectorscope or histogram.
// The host switches the measuring on (`set_scopes`) while this is shown.
// Properties: scales (the registry's `scopes`), hdr (which of its scales), generation (of the preview
//   picture, so that the diagram is loaded again).
ColumnLayout {
    id: root
    property var scales: null
    property bool hdr: false
    property string generation: ""
    property int kind: 0
    readonly property var kinds: [{ value: "waveform", label: qsTr("Waveform") }, { value: "vectorscope", label: qsTr("Colours") },
                                  { value: "histogram", label: qsTr("Histogram") }]
    readonly property string kindId: kinds[kind].value
    readonly property var activeScale: scales ? (hdr ? scales.hdr : scales.normal) : { unit: "", levels: [], targets: [] }
    // the picture that was there before the measuring began has no diagram
    property string _unmeasured: ""
    property bool _begun: false
    function _begin() {
        _unmeasured = generation
        _begun = visible
    }
    onVisibleChanged: _begin()
    Component.onCompleted: _begin()
    readonly property bool ready: diagram.status === Image.Ready

    spacing: Theme.space2
    Segmented {
        Layout.fillWidth: true
        name: qsTr("Scope")
        model: root.kinds
        selection: root.kind
        onPicked: index => root.kind = index
    }
    Rectangle {
        id: stage
        Layout.fillWidth: true
        Layout.preferredHeight: Theme.rowTall * 3
        color: Theme.stage
        radius: Theme.radiusSmall
        clip: true
        Accessible.role: Accessible.Graphic
        Accessible.name: qsTr("%1 of the picture").arg(root.kinds[root.kind].label)
        Accessible.description: root.kindId === "vectorscope" ? qsTr("Hue as direction, saturation as distance from the centre")
                : qsTr("From %1 to %2 %3").arg(root._level(0)).arg(root._level(root.activeScale.levels.length - 1)).arg(root.activeScale.unit)

        Item {
            id: plot
            readonly property bool square: root.kindId === "vectorscope"
            anchors.centerIn: parent
            height: parent.height - 2 * Theme.space2
            width: square ? height : parent.width - 2 * Theme.space2

            Image {
                id: diagram
                anchors.fill: parent
                source: !root._begun || root.generation === "" || root.generation === root._unmeasured ? "" : "image://scopes/" + root.kindId + "/" + root.generation
                cache: false
                fillMode: Image.Stretch
                Accessible.ignored: true
            }
            // Levels: from below in the waveform, from the left in the histogram.
            Repeater {
                model: plot.square ? [] : root.activeScale.levels
                delegate: Item {
                    id: level
                    required property var modelData
                    readonly property bool upright: root.kindId === "histogram"
                    x: upright ? modelData.position * plot.width : 0
                    y: upright ? 0 : (1 - modelData.position) * plot.height
                    Rectangle {
                        width: level.upright ? Theme.borderWidth : plot.width
                        height: level.upright ? plot.height : Theme.borderWidth
                        color: Theme.outline
                        opacity: Theme.disabledOpacity
                    }
                    Txt {
                        // The last label stays inside.
                        x: level.upright ? Math.min(Theme.space1, plot.width - level.x - width) : Theme.space1
                        y: level.upright ? 0 : Math.min(0, plot.height - level.y - height)
                        text: level.modelData.value
                        mono: true
                        small: true
                        muted: true
                        visible: level.modelData.value > 1
                    }
                }
            }
            Repeater {
                model: plot.square ? root.activeScale.targets : []
                delegate: Rectangle {
                    id: target
                    required property var modelData
                    x: modelData.x * plot.width - width / 2
                    y: modelData.y * plot.height - height / 2
                    width: Theme.space2
                    height: Theme.space2
                    color: Theme.transparent
                    border.color: Theme.outline
                    border.width: Theme.borderWidth
                    Txt {
                        anchors.left: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: target.modelData.name
                        small: true
                        muted: true
                    }
                }
            }
            Rectangle {
                visible: plot.square
                x: plot.width / 2
                y: plot.height / 2
                width: plot.width / 2
                height: Theme.borderWidth
                transformOrigin: Item.TopLeft
                rotation: root.scales ? -root.scales.skin_tone : 0
                color: Theme.outline
            }
        }
    }
    Txt {
        Layout.fillWidth: true
        text: root.kindId === "vectorscope" ? qsTr("The line is the direction of skin, light or dark")
                : (root.hdr ? qsTr("Brightness in nits. 203 is a white page") : qsTr("Brightness in percent. What reaches 0 or 100 may be cut off"))
        small: true
        muted: true
        wrapMode: Text.WordWrap
    }

    function _level(index) {
        var level = activeScale.levels[index]
        return level === undefined ? "" : String(level.value)
    }
}
