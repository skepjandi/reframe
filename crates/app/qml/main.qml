import QtQuick
import QtQuick.Controls
import org.reframe.app

ApplicationWindow {
    id: win
    visible: true
    width: 1440
    height: 900
    minimumWidth: 360
    minimumHeight: 480
    color: Theme.ground
    title: info.name + " - Reframe"

    Editor { id: backend }

    readonly property var info: JSON.parse(backend.snapshot)

    // The scripted check (`--selftest`) loads the window, proves the QML has no errors, and quits.
    Component.onCompleted: {
        if (Qt.application.arguments.indexOf("--selftest") >= 0)
            Qt.callLater(Qt.quit)
    }

    EditorShell {
        anchors.fill: parent
        projectName: info.name
        aspect: info.width / info.height
        fpsNum: Math.round(info.fps)
        duration: info.duration_secs * Format.ticksPerSecond
    }
}
