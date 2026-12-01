import QtQuick

// Keycaps for a shortcut: "Ctrl+B" renders as two caps. Property: keys (string joined by "+").
// Punctuation is named in words in the keymap ("BracketLeft", not "[", so the separator "+" is
// never ambiguous); the caps show the symbol. Decorative: the owning menu item or tooltip
// carries the text.
Row {
    id: root
    property string keys: ""
    spacing: Theme.space1

    Accessible.role: Accessible.StaticText
    Accessible.name: root.keys.replace(/\+/g, " plus ")

    // "BracketLeft" displays as "[", "Question" as "?" and so on.
    function symbol(name) {
        var symbols = { Plus: "+", Minus: "-", Equal: "=", BracketLeft: "[", BracketRight: "]",
                        Slash: "/", Question: "?", Comma: ",", Period: ".", Semicolon: ";",
                        Apostrophe: "'", Backslash: "\\" }
        return symbols[name] === undefined ? name : symbols[name]
    }

    Repeater {
        model: root.keys === "" ? [] : root.keys.split("+").map(symbol)
        delegate: Rectangle {
            required property string modelData
            height: Theme.iconSize
            width: Math.max(Theme.iconSize, cap.implicitWidth + Theme.space2)
            radius: Theme.radiusSmall - Theme.borderWidth
            color: Theme.field
            border.width: Theme.borderWidth
            border.color: Theme.outline
            Txt {
                id: cap
                anchors.centerIn: parent
                text: parent.modelData
                mono: true
                small: true
                muted: true
            }
        }
    }
}
