import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import org.reframe.app

ApplicationWindow {
    id: win
    visible: true
    width: 1440
    height: 900
    minimumWidth: 980
    minimumHeight: 620
    color: Theme.ground
    title: info.name + " - Reframe"

    Editor { id: backend }

    readonly property var info: JSON.parse(backend.snapshot)
    readonly property real aspect: info.width / info.height

    // The scripted check (`--selftest`) loads the window, proves the QML has no errors, and quits.
    Component.onCompleted: {
        if (Qt.application.arguments.indexOf("--selftest") >= 0)
            Qt.callLater(Qt.quit)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Theme.gap
        spacing: Theme.gap

        // top bar
        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: Theme.row + 4
            spacing: Theme.gap

            Label {
                text: "Reframe"
                color: Theme.text
                font.pixelSize: 15
                font.weight: Font.DemiBold
                leftPadding: Theme.gap
            }
            Label {
                text: info.name
                color: Theme.muted
                font.pixelSize: Theme.fontSize
            }
            Item { Layout.fillWidth: true }
            Label {
                text: info.width + " x " + info.height + "  " + info.fps + " fps"
                color: Theme.muted
                font.pixelSize: Theme.fontSizeSmall
            }
            Button {
                id: exportButton
                text: "Export"
                enabled: false
                implicitHeight: Theme.row
                Accessible.name: "Export"
                contentItem: Label {
                    text: exportButton.text
                    color: Theme.textOnAccent
                    font.pixelSize: Theme.fontSize
                    font.weight: Font.DemiBold
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }
                background: Rectangle {
                    radius: Theme.radiusSmall
                    color: Theme.accent
                    opacity: exportButton.enabled ? 1 : 0.35
                }
            }
        }

        // media | player | details
        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: Theme.gap

            Panel {
                title: "Media"
                Layout.preferredWidth: 340
                Layout.fillHeight: true
                Label {
                    anchors.centerIn: parent
                    text: "Import media to begin"
                    color: Theme.muted
                    font.pixelSize: Theme.fontSize
                }
            }

            Panel {
                title: "Player"
                Layout.fillWidth: true
                Layout.fillHeight: true

                Item {
                    anchors.fill: parent
                    anchors.margins: Theme.pad
                    Rectangle {
                        id: stage
                        anchors.centerIn: parent
                        readonly property real maxW: parent.width
                        readonly property real maxH: parent.height
                        width: Math.min(maxW, maxH * win.aspect)
                        height: width / win.aspect
                        color: "#000000"
                        radius: Theme.radiusSmall
                        border.width: 1
                        border.color: Theme.border
                    }
                }
            }

            Panel {
                title: "Details"
                Layout.preferredWidth: 320
                Layout.fillHeight: true
                Label {
                    anchors.centerIn: parent
                    text: "Select a clip"
                    color: Theme.muted
                    font.pixelSize: Theme.fontSize
                }
            }
        }

        // timeline
        Panel {
            title: "Timeline"
            Layout.fillWidth: true
            Layout.preferredHeight: 280

            Column {
                anchors.fill: parent
                anchors.margins: Theme.pad
                spacing: Theme.gap

                Repeater {
                    model: [
                        { name: "Overlay", tint: Theme.clipOverlay },
                        { name: "Main", tint: Theme.clipVideo },
                        { name: "Audio", tint: Theme.clipAudio }
                    ]
                    delegate: Rectangle {
                        required property var modelData
                        width: parent.width
                        height: Theme.trackHeight
                        radius: Theme.radiusSmall
                        color: Theme.field
                        Rectangle {
                            width: 4
                            height: parent.height - 12
                            anchors.verticalCenter: parent.verticalCenter
                            x: 6
                            radius: 2
                            color: modelData.tint
                        }
                        Label {
                            anchors.verticalCenter: parent.verticalCenter
                            leftPadding: Theme.pad + 8
                            text: modelData.name
                            color: Theme.muted
                            font.pixelSize: Theme.fontSizeSmall
                        }
                    }
                }
            }
        }
    }
}
