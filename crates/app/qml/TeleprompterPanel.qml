import QtQuick.Controls
import QtQuick
import QtQuick.Layouts

// Script and settings, saved with the project. TeleprompterPresent.qml shows the script.
ColumnLayout {
    id: root
    property var settings: ({})
    signal settingsEdited(var values)
    signal presentRequested
    property bool recording: false
    property bool canRecord: true
    signal recordRequested(bool on)

    spacing: Theme.space2
    TextArea {
        id: script
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.minimumHeight: Theme.rowTall * 3
        Accessible.name: qsTr("Teleprompter script")
        placeholderText: qsTr("Paste or type your script")
        wrapMode: TextEdit.Wrap
        selectByMouse: true
        color: Theme.text
        placeholderTextColor: Theme.muted
        selectionColor: Theme.accent
        selectedTextColor: Theme.textOnAccent
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
        background: Rectangle {
            color: Theme.field
            radius: Theme.radiusSmall
            border.width: script.activeFocus ? Theme.focusWidth : Theme.borderWidth
            border.color: script.activeFocus ? Theme.accent : Theme.outline
        }
        // follows the project (undo, another project) except while it is being typed in
        readonly property string saved: root.settings.script || ""
        onSavedChanged: if (text !== saved && !activeFocus) text = saved
        Component.onCompleted: text = saved
        onTextChanged: if (activeFocus && text !== saved) root.settingsEdited({ script: text })
        Keys.onEscapePressed: focus = false
    }
    StackedSlider {
        Layout.fillWidth: true
        label: qsTr("Scroll speed")
        from: 0
        to: 20
        step: 0.25
        decimals: 2
        suffix: " lines/s"
        follows: (typeof root.settings.speed === "number" ? root.settings.speed : 100) / 100
        onMoved: value => root.settingsEdited({ speed: Math.round(value * 100) })
    }
    StackedSlider {
        Layout.fillWidth: true
        label: qsTr("Font size")
        from: 8
        to: 180
        step: 1
        decimals: 0
        suffix: " px"
        follows: root.settings.font_size || 64
        onMoved: value => root.settingsEdited({ font_size: value })
    }
    StackedSlider {
        Layout.fillWidth: true
        label: qsTr("Countdown")
        from: 0
        to: 60
        step: 1
        decimals: 0
        suffix: " s"
        follows: root.settings.countdown_seconds || 0
        onMoved: value => root.settingsEdited({ countdown_seconds: Math.round(value) })
    }
    Toggle {
        text: qsTr("Mirror script")
        follows: root.settings.mirror || false
        onToggled: value => root.settingsEdited({ mirror: value })
    }
    Btn {
        Layout.fillWidth: true
        text: qsTr("Present")
        icon: "maximize-2"
        name: qsTr("Open full-screen teleprompter")
        variant: "primary"
        enabled: !!root.settings.script
        onActivated: root.presentRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: root.recording ? "square" : "mic"
        title: root.recording ? qsTr("Stop and add the voice-over") : qsTr("Record while reading")
        enabled: root.canRecord && (root.recording || !!root.settings.script)
        subtitle: !root.canRecord ? qsTr("Not on this device yet; import a recording instead") : root.recording ? qsTr("Recording from the microphone") : qsTr("Records a voice-over while the script scrolls")
        name: title
        danger: root.recording
        chevron: false
        onActivated: root.recordRequested(!root.recording)
    }
}
