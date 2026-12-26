import QtQuick

// Over the player while it shows a still: its name, its language, how small people see it, and what
// others cover. Properties: still (the published `open_still`), revision, small and covered (what is
// shown), closable. Signals: languagePicked(string), wordsRequested(), closed().
Item {
    id: root
    property var still: null
    property real revision: 0
    property bool small: false
    property bool covered: false
    property bool closable: true // there is a video to go back to
    readonly property var languages: [""].concat((still ? still.languages : []).map(function (own) { return own.language }))
    signal languagePicked(string language)
    signal wordsRequested
    signal closed

    Rectangle {
        id: bar
        width: Math.min(parent.width - 2 * Theme.space2, content.width + 2 * Theme.space2)
        height: content.height + 2 * Theme.space1
        anchors.horizontalCenter: parent.horizontalCenter
        y: Theme.space2
        radius: Theme.radiusSmall
        color: Theme.panel
        border.width: Theme.borderWidth
        border.color: Theme.border
        Row {
            id: content
            anchors.centerIn: parent
            spacing: Theme.space1
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, Theme.phone ? 96 : 220)
                text: root.still ? root.still.name : ""
            }
            Dropdown {
                visible: root.languages.length > 1
                width: 96
                name: qsTr("Language")
                model: root.languages.map(function (language) { return { value: language, label: language === "" ? qsTr("First") : language } })
                selection: root.still ? root.languages.indexOf(root.still.language) : 0
                onPicked: (index, value) => root.languagePicked(value)
            }
            IconBtn { icon: "languages"; name: qsTr("Words in other languages"); onActivated: root.wordsRequested() }
            IconBtn {
                icon: "minimize-2"
                name: qsTr("As small as people see it")
                checked: root.small
                onActivated: root.small = !root.small
            }
            IconBtn {
                visible: root.still !== null && root.still.covered.length > 0
                icon: "panel-top"
                name: qsTr("What the app covers")
                checked: root.covered
                onActivated: root.covered = !root.covered
            }
            Btn { visible: root.closable; text: qsTr("Done"); onActivated: root.closed() }
        }
    }
    Rectangle {
        visible: root.small && root.still !== null
        anchors.left: parent.left
        anchors.bottom: parent.bottom
        anchors.margins: Theme.space2
        width: 160 + 2 * Theme.space1
        height: tiny.height + 2 * Theme.space1
        color: Theme.panel
        radius: Theme.radiusSmall
        Image {
            id: tiny
            x: Theme.space1
            y: Theme.space1
            width: 160
            height: root.still ? Math.min(284, 160 * root.still.height / root.still.width) : 0
            fillMode: Image.PreserveAspectFit
            asynchronous: true
            source: parent.visible && root.still ? "image://thumbs/still/" + root.still.id + "/" + Math.max(16, Math.round(height * 2)) + "/" + root.revision : ""
            Accessible.role: Accessible.Graphic
            Accessible.name: qsTr("The picture as small as in a list")
        }
    }
}
