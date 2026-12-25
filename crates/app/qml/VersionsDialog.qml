import QtQuick

// Versions side by side, playing together in a loop. Properties: offer (the published offer or null),
// ask (the question that waits for the choice, or -1 when it was made before), aspect (width by height
// of the picture), run (the assistant's action). Signal: watchRequested() after the player shows one.
Modal {
    id: root
    property var offer: null
    property int ask: -1
    property real aspect: 1
    property var run: function (action, args) { return ({ ok: false }) }
    property bool playing: !Theme.reducedMotion
    property int picture: 0
    property string problem: ""
    readonly property var versions: offer ? offer.versions : []
    readonly property int ready: offer ? offer.ready : 0
    readonly property bool side: !Theme.phone
    signal watchRequested

    title: qsTr("Compare the versions")
    acceptText: ask >= 0 ? qsTr("None of these") : qsTr("Close")
    rejectText: ""
    width: docked ? (parent ? parent.width : 0) : Math.min(Theme.controlHeight * 36, (parent ? parent.width : 0) - 2 * Theme.space4)
    onAboutToShow: {
        problem = ""
        note.text = ""
        playing = !Theme.reducedMotion
        picture = 0
        tiles.positionViewAtBeginning()
    }
    onAccepted: if (ask >= 0) reply(qsTr("None of these"))
    // offered again while it was open, or thrown away
    onVersionsChanged: if (opened && versions.length === 0) close()

    function reply(answer) {
        var words = note.text.trim()
        var result = run("answer", { ask: ask, text: words !== "" ? answer + "\n" + words : answer })
        problem = result.ok ? "" : Format.told(result.error)
        return result.ok
    }
    function choose(version) {
        var result = ask >= 0 ? ({ ok: reply(version.label) }) : run("choose_version", { draft: version.draft })
        if (result.ok)
            close()
        else if (result.error)
            problem = Format.told(result.error)
    }
    function watch(version) {
        if (run("look_at_draft", { draft: version.draft }).ok) {
            close()
            watchRequested()
        }
    }
    Timer {
        interval: 100  // versions.rs draws ten pictures for each second
        repeat: true
        running: root.visible && root.playing && root.ready > 1
        onTriggered: root.picture = (root.picture + 1) % root.ready
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space2
        ListView {
            id: tiles
            readonly property real tile: root.side ? (width - (root.versions.length - 1) * spacing) / Math.max(1, root.versions.length)
                                                   : width - Theme.space4 * 2
            readonly property real pictureHeight: Math.min(tile / root.aspect, (root.parent ? root.parent.height : 0) * 0.5)
            width: parent.width
            height: pictureHeight + 2 * Theme.controlHeight + Theme.space4 + 3 * Theme.space1
            orientation: ListView.Horizontal
            spacing: Theme.space2
            interactive: !root.side
            snapMode: ListView.SnapToItem
            boundsBehavior: Flickable.StopAtBounds
            clip: true
            model: root.versions
            delegate: Column {
                id: tile
                required property var modelData
                required property int index
                readonly property bool inProject: root.offer !== null && root.offer.picked === modelData.draft
                width: tiles.tile
                spacing: Theme.space1
                Rectangle {
                    width: parent.width
                    height: tiles.pictureHeight
                    color: Theme.ground
                    radius: Theme.radius
                    Image {
                        anchors.fill: parent
                        visible: root.ready > 0
                        source: root.ready > 0 && root.visible
                                ? "image://thumbs/version/" + tile.modelData.draft + "/" + root.picture + "/" + root.offer.id : ""
                        fillMode: Image.PreserveAspectFit
                        cache: false
                        Accessible.role: Accessible.Graphic
                        Accessible.name: tile.modelData.label
                    }
                    Txt {
                        anchors.centerIn: parent
                        visible: root.ready === 0
                        text: qsTr("Drawing")
                        muted: true
                    }
                }
                Txt {
                    width: parent.width
                    height: Theme.space4 + Theme.space1
                    text: tile.modelData.label
                    textFormat: Text.PlainText
                    font.weight: Font.DemiBold
                }
                Btn {
                    width: parent.width
                    variant: "primary"
                    enabled: !tile.inProject
                    text: tile.inProject ? qsTr("In the project") : qsTr("Use this")
                    name: text + ": " + tile.modelData.label
                    onActivated: root.choose(tile.modelData)
                }
                Btn {
                    width: parent.width
                    text: qsTr("Watch in the player")
                    name: text + ": " + tile.modelData.label
                    onActivated: root.watch(tile.modelData)
                }
            }
        }
        Btn {
            visible: root.ready > 1
            text: root.playing ? qsTr("Pause") : qsTr("Play")
            icon: root.playing ? "pause" : "play"
            onActivated: root.playing = !root.playing
        }
        Field {
            id: note
            visible: root.ask >= 0
            width: parent.width
            name: qsTr("Say something to it")
            placeholder: qsTr("Such as: the type of the first with the colours of the second")
            onAccepted: {
                if (text.trim() === "")
                    return
                var result = root.run("answer", { ask: root.ask, text: text.trim() })
                root.problem = result.ok ? "" : Format.told(result.error)
                if (result.ok)
                    root.close()
            }
        }
        Txt {
            visible: root.problem !== ""
            width: parent.width
            text: root.problem
            textFormat: Text.PlainText
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
}
