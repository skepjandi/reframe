import QtQuick

// A timecode readout HH:MM:SS:FF in the mono face (fixed-width digits, so a running value does not
// jitter). Properties: ticks (integer ticks), fpsNum, fpsDen, large, muted.
Txt {
    id: root
    property real ticks: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property bool large: false

    mono: true
    text: Format.timecode(ticks, fpsNum, fpsDen)
    font.pixelSize: large ? Theme.fontSizeLarge : Theme.fontSizeMono
    font.weight: large ? Font.Medium : Font.Normal
    elide: Text.ElideNone
    Accessible.role: Accessible.StaticText
    Accessible.name: qsTr("Timecode %1").arg(text)
}
