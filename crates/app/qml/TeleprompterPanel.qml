import QtQuick.Controls
import QtQuick
import QtQuick.Layouts

// Script and settings are saved through the Rust project operation; playback position is a Rust snapshot.
ColumnLayout {
    id: root
    property var settings: ({})
    property var live: ({})
    property bool playing: false
    signal settingsEdited(var values)
    signal playRequested(bool playing)
    signal presentRequested

    spacing: Theme.space2
    TextArea {
        id: script
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.minimumHeight: Theme.rowTall * 3
        Accessible.name: "Teleprompter script"
        placeholderText: "Paste or type your script"
        wrapMode: TextEdit.Wrap
        selectByMouse: true
        color: Theme.text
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
        text: root.settings.script || ""
        onTextChanged: if (activeFocus) root.settingsEdited({ script: text })
    }
    StackedSlider {
        Layout.fillWidth: true
        label: "Scroll speed"
        from: 0
        to: 20
        step: 0.25
        decimals: 2
        suffix: " lines/s"
        value: (typeof root.settings.speed === "number" ? root.settings.speed : 100) / 100
        onMoved: value => root.settingsEdited({ speed: Math.round(value * 100) })
    }
    StackedSlider {
        Layout.fillWidth: true
        label: "Font size"
        from: 8
        to: 180
        step: 1
        decimals: 0
        suffix: " px"
        value: root.settings.font_size || 64
        onMoved: value => root.settingsEdited({ font_size: value })
    }
    StackedSlider {
        Layout.fillWidth: true
        label: "Countdown"
        from: 0
        to: 60
        step: 1
        decimals: 0
        suffix: " s"
        value: root.settings.countdown_seconds || 0
        onMoved: value => root.settingsEdited({ countdown_seconds: Math.round(value) })
    }
    Toggle {
        text: "Mirror script"
        checked: root.settings.mirror || false
        onToggled: value => root.settingsEdited({ mirror: value })
    }
    RowLayout {
        Layout.fillWidth: true
        Btn {
            Layout.fillWidth: true
            text: root.playing ? "Pause" : "Play"
            icon: root.playing ? "pause" : "play"
            name: root.playing ? "Pause teleprompter scroll" : "Play teleprompter scroll"
            onActivated: root.playRequested(!root.playing)
        }
        Btn {
            Layout.fillWidth: true
            text: "Present"
            icon: "maximize-2"
            name: "Open full-screen teleprompter"
            variant: "primary"
            onActivated: root.presentRequested()
        }
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "mic"
        title: "Voice-over recording hook"
        subtitle: "Recorder integration seam: crates/audio Recorder is not wired to the app yet"
        name: "Voice-over recording integration seam"
        enabled: false
        chevron: false
    }
}
