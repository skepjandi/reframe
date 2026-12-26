import QtQuick
import QtQuick.Controls

// A text field of several lines that grows with its text; Enter makes a new line.
// Properties: name (accessible name, required), follows (the host's text, shown whenever the box is
//   not being typed in). Signal: committed(text) when a changed text is left. Esc puts it back.
TextArea {
    id: root
    property string name: ""
    property string follows: ""
    signal committed(string text)

    implicitHeight: Math.max(Theme.rowTall * 2, contentHeight + topPadding + bottomPadding)
    wrapMode: TextArea.Wrap
    color: Theme.text
    selectionColor: Theme.accent
    selectedTextColor: Theme.textOnAccent
    font.family: Theme.fontFamily
    font.pixelSize: Theme.fontSize
    Accessible.name: name
    Accessible.ignored: Covered.hides(root)
    background: Rectangle {
        color: Theme.field
        radius: Theme.radiusSmall
        border.width: root.activeFocus ? Theme.focusWidth : Theme.borderWidth
        border.color: root.activeFocus ? Theme.accent : Theme.outline
    }
    onFollowsChanged: if (!activeFocus) text = follows
    Component.onCompleted: text = follows
    onActiveFocusChanged: {
        if (activeFocus)
            return
        if (text !== follows)
            committed(text)
        text = follows // what the host made of it
    }
    Keys.onEscapePressed: {
        text = follows
        focus = false
    }
}
