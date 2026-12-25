import QtQuick

// One thing the agent did: a line that opens to its arguments, its result and the pictures the
// agent looked at. Properties: item (the published step), details (fetched when it opens).
// Signal: detailsRequested().
Column {
    id: root
    property var item: ({})
    property var details: null
    property bool open: false
    readonly property string title: item.label ? item.label : ChatText.tool(item.tool || "")
    readonly property bool failed: item.state === "failed"
    readonly property bool busy: item.state === "running" || item.state === "writing"
    signal detailsRequested
    signal fileRequested(string what)
    readonly property bool canOpen: Qt.platform.os !== "android" && Qt.platform.os !== "ios"

    Interactive {
        id: line
        width: parent.width
        name: root.title + (root.failed ? qsTr(", failed") : (root.busy ? qsTr(", running") : qsTr(", done")))
        tip: root.open ? qsTr("Hide details") : qsTr("Show details")
        enabled: !root.busy
        opacity: 1
        Accessible.role: Accessible.Button
        onActivated: {
            root.open = !root.open
            if (root.open)
                root.detailsRequested()
        }
        Rectangle {
            anchors.fill: parent
            radius: Theme.radiusSmall
            color: line.stateLayer
        }
        Icon {
            id: state
            x: Theme.space1
            anchors.verticalCenter: parent.verticalCenter
            size: Theme.iconSizeSmall
            name: root.failed ? "circle-x" : (root.busy ? "circle-dot" : "check")
            color: root.failed ? Theme.danger : (root.busy ? Theme.text : Theme.muted)
        }
        Txt {
            anchors.left: state.right
            anchors.leftMargin: Theme.space2
            anchors.right: chevron.left
            anchors.rightMargin: Theme.space1
            anchors.verticalCenter: parent.verticalCenter
            text: root.title
            textFormat: Text.PlainText
            muted: !root.busy
        }
        Icon {
            id: chevron
            visible: !root.busy
            anchors.right: parent.right
            anchors.rightMargin: Theme.space1
            anchors.verticalCenter: parent.verticalCenter
            size: Theme.iconSizeSmall
            name: root.open ? "chevron-up" : "chevron-down"
            color: Theme.muted
        }
    }
    Rectangle {  // a finished export
        visible: !!root.item.exported
        width: parent.width
        height: visible ? file.implicitHeight + 2 * Theme.space2 : 0
        radius: Theme.radius
        color: Theme.raised
        Accessible.role: Accessible.Grouping
        Accessible.name: qsTr("Finished export")
        Column {
            id: file
            x: Theme.pad
            y: Theme.space2
            width: parent.width - 2 * Theme.pad
            spacing: Theme.space1
            Txt {
                width: parent.width
                text: (root.item.exported || "").replace(/^exports\//, "")
                textFormat: Text.PlainText
                font.weight: Font.Medium
                elide: Text.ElideMiddle
            }
            Txt {
                width: parent.width
                text: qsTr("In the folder “exports” of this project")
                muted: true
                small: true
            }
            Flow {
                visible: root.canOpen
                width: parent.width
                spacing: Theme.space1
                Btn { text: qsTr("Play"); icon: "play"; name: qsTr("Play the exported file"); onActivated: root.fileRequested("file") }
                Btn { text: qsTr("Show in folder"); icon: "folder-open"; variant: "ghost"; onActivated: root.fileRequested("folder") }
            }
        }
    }
    Loader {
        active: root.open && root.details !== null
        visible: active
        width: parent.width
        sourceComponent: Column {
            spacing: Theme.space2
            bottomPadding: Theme.space2
            Repeater {
                model: [{ title: qsTr("Sent"), text: root.details.arguments }, { title: qsTr("Result"), text: root.details.result }]
                ChatCode {
                    required property var modelData
                    width: root.width
                    title: modelData.title
                    text: modelData.text
                }
            }
            Repeater {
                model: root.details.pictures
                Image {
                    required property string modelData
                    width: Math.min(root.width, implicitWidth)
                    source: modelData
                    fillMode: Image.PreserveAspectFit
                    Accessible.role: Accessible.Graphic
                    Accessible.name: qsTr("A picture the agent looked at")
                }
            }
        }
    }
}
