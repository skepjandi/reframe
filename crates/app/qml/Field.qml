import QtQuick
import QtQuick.Controls

// A single-line text field (IME and right-to-left handled by TextInput). Properties: text,
// placeholder, icon (leading), clearable, invalid, password, name (accessible name, required).
// Signals: edited(string) on every user change, accepted() on Enter. Esc clears focus.
FocusScope {
    id: root
    property alias text: input.text
    property string placeholder: ""
    property string icon: ""
    property bool clearable: false
    property bool invalid: false
    property bool password: false
    property bool mono: false
    property string name: ""
    readonly property bool hovered: hover.hovered
    signal edited(string text)
    signal accepted

    // The host's text, when set: shown whenever the field is not being typed in.
    property var follows: undefined
    function _follow() {
        if (follows !== undefined && !input.activeFocus)
            input.text = String(follows)
    }
    onFollowsChanged: _follow()
    Component.onCompleted: _follow()
    // Enter, or leaving the field with a changed text; needs `follows`.
    signal committed(string text)
    function _commit() {
        if (follows !== undefined && input.text !== String(follows))
            committed(input.text)
        // what the host made of it: the new value, or the old one when it refused
        if (follows !== undefined)
            input.text = String(follows)
    }

    function _inPopup() {
        for (var item = root; item !== null; item = item.parent)
            if (item === Overlay.overlay)
                return true
        return false
    }

    activeFocusOnTab: true
    onActiveFocusChanged: if (activeFocus) input.forceActiveFocus()
    implicitHeight: Theme.controlHeight
    implicitWidth: 200
    opacity: enabled ? 1 : Theme.disabledOpacity
    Accessible.role: Accessible.EditableText
    Accessible.name: name
    Accessible.focusable: true

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: Theme.field
        border.width: root.activeFocus || root.invalid ? Theme.focusWidth : Theme.borderWidth
        border.color: root.invalid ? Theme.danger : (root.activeFocus ? Theme.accent
                                                     : (root.hovered ? Theme.muted : Theme.outline))
    }
    HoverHandler {
        id: hover
        cursorShape: Qt.IBeamCursor
    }
    TapHandler {
        onTapped: input.forceActiveFocus()
    }
    Icon {
        id: lead
        visible: root.icon !== ""
        name: root.icon
        size: Theme.iconSizeSmall + 2
        color: Theme.muted
        x: Theme.space2
        anchors.verticalCenter: parent.verticalCenter
    }
    TextInput {
        id: input
        anchors.left: lead.visible ? lead.right : parent.left
        anchors.right: clear.visible ? clear.left : parent.right
        anchors.leftMargin: Theme.space2
        anchors.rightMargin: Theme.space2
        anchors.verticalCenter: parent.verticalCenter
        color: Theme.text
        selectionColor: Theme.accent
        selectedTextColor: Theme.textOnAccent
        font.family: root.mono ? Theme.monoFamily : Theme.fontFamily
        font.pixelSize: root.mono ? Theme.fontSizeMono : Theme.fontSize
        echoMode: root.password ? TextInput.Password : TextInput.Normal
        clip: true
        selectByMouse: true
        activeFocusOnTab: false
        Accessible.name: root.name
        Accessible.role: Accessible.EditableText
        onTextEdited: root.edited(text)
        onAccepted: {
            root.accepted()
            root._commit()
        }
        onActiveFocusChanged: if (!activeFocus) {
            root._commit()
        }
        Keys.onEscapePressed: event => {
            if (root.follows !== undefined)
                input.text = String(root.follows)
            root.focus = false
            // in a dialog the same press closes it
            event.accepted = !root._inPopup()
        }
        Txt {
            visible: input.text === "" && !input.preeditText
            text: root.placeholder
            muted: true
            anchors.verticalCenter: parent.verticalCenter
        }
    }
    Interactive {
        id: clear
        visible: root.clearable && input.text !== ""
        name: qsTr("Clear %1").arg(root.name)
        width: Theme.controlHeight - 4
        height: width
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        activeFocusOnTab: false
        onActivated: {
            input.text = ""
            root.edited("")
            input.forceActiveFocus()
        }
        Icon {
            anchors.centerIn: parent
            name: "x"
            size: Theme.iconSizeSmall
            color: Theme.muted
        }
    }
}
