import QtQuick

// A small status pill or dot. Properties: text (empty = dot), tone: "neutral" | "accent" |
// "danger" | "success". Decorative unless `text` is set; the owning control names the state.
Rectangle {
    id: root
    property string text: ""
    property string tone: "neutral"

    readonly property color _fill: tone === "accent" ? Theme.accent
            : tone === "danger" ? Theme.danger : tone === "success" ? Theme.success : Theme.raised
    readonly property color _fg: tone === "neutral" ? Theme.text : Theme.textOnAccent

    implicitHeight: text === "" ? 8 : 18
    implicitWidth: text === "" ? 8 : Math.max(implicitHeight, label.implicitWidth + 2 * Theme.space2)
    radius: height / 2
    color: _fill
    border.width: tone === "neutral" ? Theme.borderWidth : 0
    border.color: Theme.outline
    Accessible.role: Accessible.StaticText
    Accessible.name: text
    Accessible.ignored: text === ""

    Txt {
        id: label
        anchors.centerIn: parent
        visible: root.text !== ""
        text: root.text
        color: root._fg
        small: true
        font.weight: Font.DemiBold
    }
}
