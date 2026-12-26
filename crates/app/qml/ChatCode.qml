import QtQuick

// Text in the mono face that can be selected: code of an answer, or what a step sent and got.
// Long lines wrap, and it scrolls when it is long. Properties: title, text.
Column {
    id: root
    property string title: ""
    property alias text: body.text
    spacing: Theme.space1
    Txt {
        visible: root.title !== ""
        text: root.title
        muted: true
        small: true
    }
    Rectangle {
        width: parent.width
        height: Math.min(body.implicitHeight + 2 * Theme.space2, Theme.rowTall * 4)
        radius: Theme.radiusSmall
        color: Theme.field
        border.width: Theme.borderWidth
        border.color: Theme.border
        ScrollArea {
            anchors.fill: parent
            anchors.margins: Theme.space2
            name: root.title !== "" ? root.title : qsTr("Code")
            activeFocusOnTab: contentHeight > height
            interactive: contentHeight > height
            TextEdit {
                id: body
                width: parent.width - (Theme.phone ? 0 : Theme.space3)
                readOnly: true
                selectByMouse: !Theme.touch
                activeFocusOnTab: false
                textFormat: TextEdit.PlainText
                wrapMode: TextEdit.Wrap
                color: Theme.text
                selectionColor: Theme.accent
                selectedTextColor: Theme.textOnAccent
                font.family: Theme.monoFamily
                font.pixelSize: Theme.fontSizeMono
                Accessible.name: text
            }
        }
    }
}
