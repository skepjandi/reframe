import QtQuick

// Themed text. `mono` switches to the tabular numeral face (timecodes, numeric fields).
// Properties: mono, muted, small, plus everything of Text. Names and file contents come from others,
// so nothing is read as markup, which could also load pictures from the internet.
Text {
    property bool mono: false
    property bool muted: false
    property bool small: false

    textFormat: Text.PlainText
    color: muted ? Theme.muted : Theme.text
    font.family: mono ? Theme.monoFamily : Theme.fontFamily
    font.pixelSize: small ? Theme.fontSizeSmall : (mono ? Theme.fontSizeMono : Theme.fontSize)
    elide: Text.ElideRight
    verticalAlignment: Text.AlignVCenter
}
