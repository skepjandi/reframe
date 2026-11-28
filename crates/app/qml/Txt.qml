import QtQuick

// Themed text. `mono` switches to the tabular numeral face (timecodes, numeric fields).
// Properties: mono, muted, small, plus everything of Text.
Text {
    property bool mono: false
    property bool muted: false
    property bool small: false

    color: muted ? Theme.muted : Theme.text
    font.family: mono ? Theme.monoFamily : Theme.fontFamily
    font.pixelSize: small ? Theme.fontSizeSmall : (mono ? Theme.fontSizeMono : Theme.fontSize)
    elide: Text.ElideRight
    verticalAlignment: Text.AlignVCenter
}
