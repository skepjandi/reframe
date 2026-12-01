import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Full-window reading surface. Scroll position and countdown are computed in Rust.
Popup {
    id: root
    property string script: ""
    property real fontSize: 64
    property bool mirror: false
    property bool playing: false
    property real positionLines: 0
    property int countdownSeconds: 0
    property real playhead: 0
    property real duration: 0
    property int fpsNum: 30
    property int fpsDen: 1
    signal playRequested(bool playing)
    signal seekRequested(real ticks)

    parent: Overlay.overlay
    width: Overlay.overlay.width
    height: Overlay.overlay.height
    padding: Theme.space4
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    background: Rectangle { color: Theme.ground }

    contentItem: ColumnLayout {
        spacing: Theme.space3
        RowLayout {
            Layout.fillWidth: true
            Txt { Layout.fillWidth: true; text: "Teleprompter"; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
            IconBtn { icon: "x"; name: "Close teleprompter"; onActivated: root.close() }
        }
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            Flickable {
                id: scrollArea
                anchors.fill: parent
                contentWidth: width
                contentHeight: scriptText.implicitHeight
                interactive: true
                boundsBehavior: Flickable.StopAtBounds
                contentY: Math.min(Math.max(0, root.positionLines * scriptText.font.pixelSize * 1.4),
                                    Math.max(0, contentHeight - height))
                Text {
                    id: scriptText
                    width: scrollArea.width
                    text: root.script
                    wrapMode: Text.WordWrap
                    horizontalAlignment: Text.AlignHCenter
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: root.fontSize
                    lineHeight: 1.4
                    lineHeightMode: Text.ProportionalHeight
                    transform: Scale { origin.x: scriptText.width / 2; xScale: root.mirror ? -1 : 1 }
                }
            }
            Txt {
                anchors.centerIn: parent
                visible: root.countdownSeconds > 0
                text: String(root.countdownSeconds)
                color: Theme.text
                font.pixelSize: Math.min(root.fontSize * 2, 180)
                font.weight: Font.Bold
                Accessible.name: "Countdown"
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Btn {
                text: root.playing ? "Pause" : "Play"
                icon: root.playing ? "pause" : "play"
                name: root.playing ? "Pause teleprompter scroll" : "Play teleprompter scroll"
                onActivated: root.playRequested(!root.playing)
            }
            Scrubber {
                Layout.fillWidth: true
                value: root.playhead
                duration: root.duration
                fpsNum: root.fpsNum
                fpsDen: root.fpsDen
                name: "Scrub teleprompter position"
                onSeekRequested: ticks => root.seekRequested(ticks)
            }
        }
    }
}
