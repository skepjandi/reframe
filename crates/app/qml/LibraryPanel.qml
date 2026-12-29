import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Everything that comes with reframe, and the user's own folders: icons, shapes, backgrounds, sounds,
// music and stickers. Tapping one adds it at the playhead.
// Properties: run (the session's actions), canFolder (folders can be chosen here). Signals:
// folderRequested(), added(result).
ColumnLayout {
    id: root
    property var run: function (action, args) { return ({ ok: false }) }
    property bool canFolder: true
    property string kind: ""
    property var items: []
    property var folders: []
    property string heard: ""
    signal folderRequested
    signal added(var result)
    readonly property var kinds: [
        { value: "", label: qsTr("Everything") }, { value: "favourite", label: qsTr("Favourites") },
        { value: "icon", label: qsTr("Icons") }, { value: "shape", label: qsTr("Shapes") },
        { value: "background", label: qsTr("Backgrounds") }, { value: "sound", label: qsTr("Sound effects") },
        { value: "music", label: qsTr("Music loops") }, { value: "sticker", label: qsTr("Stickers") },
        { value: "own", label: qsTr("Your folders") }
    ]
    readonly property var glyphs: ({ sound: "audio-lines", music: "audio-lines", sticker: "sticker", picture: "image", video: "film", background: "image" })

    spacing: Theme.space2
    Component.onCompleted: look()
    Component.onDestruction: if (heard !== "") run("listen_to_library", {})

    function look() {
        var args = { query: search.text }
        if (kind !== "")
            args.kind = kind
        var found = run("search_library", args)
        items = found.ok ? found.data.items : []
        folders = found.ok ? found.data.folders : []
    }
    function hear(item) {
        var stop = heard === item.key
        var played = run("listen_to_library", stop ? {} : { key: item.key })
        heard = !stop && played.ok ? item.key : ""
    }
    function add(item) {
        if (heard !== "")
            hear({ key: heard })
        added(run("add_from_library", { key: item.key }))
    }
    function picture(item) {
        if (item.path)
            return "data:image/svg+xml;utf8," + encodeURIComponent( // not text below
                    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="'
                    + (item.kind === "shape" && ["shape/ring", "shape/frame", "shape/line"].indexOf(item.key) < 0 ? Format.hex(Theme.text) : "none")
                    + '" stroke="' + Format.hex(Theme.text) + '" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="' + item.path + '"/></svg>') // text again // text again
        return item.kind === "background" ? "image://thumbs/stock/" + item.key.split("/")[1] : ""
    }

    Field {
        id: search
        Layout.fillWidth: true
        name: qsTr("Search the library")
        placeholder: qsTr("Search, such as arrow, money or calm")
        icon: "search"
        clearable: true
        onEdited: wait.restart()
    }
    Timer { id: wait; interval: 150; onTriggered: root.look() }
    Dropdown {
        Layout.fillWidth: true
        name: qsTr("What to show")
        model: root.kinds
        selection: Math.max(0, root.kinds.findIndex(function (entry) { return entry.value === root.kind }))
        onPicked: (index, value) => {
            root.kind = value
            root.look()
        }
    }
    GridView {
        id: grid
        objectName: "library-grid"
        // as in OptionGrid: the space around the tiles and the lane of the bar lie outside
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.margins: -Theme.space1
        Layout.rightMargin: Theme.touch ? -Theme.space1 : -Theme.space3
        Layout.bottomMargin: 0
        visible: root.items.length > 0
        clip: true
        model: root.items
        readonly property int columns: Math.max(2, Math.floor(width / (Theme.rowTall * 2)))
        cellWidth: Math.floor((root.width + 2 * Theme.space1) / columns)
        cellHeight: Theme.rowTall * 2 + Theme.space4
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: ThemedScrollBar {}
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Library")
        delegate: Item {
            id: cell
            required property var modelData
            readonly property var item: modelData || ({ key: "", name: "", kind: "", favourite: false })
            readonly property bool sounds: item.kind === "sound" || item.kind === "music"
            width: grid.cellWidth
            height: grid.cellHeight
            Interactive {
                anchors.fill: parent
                anchors.margins: Theme.space1
                name: qsTr("Add %1").arg(cell.item.name)
                excluded: [listen, keep]
                onActivated: root.add(cell.item)
                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusSmall
                    color: Theme.raised
                    border.width: Theme.borderWidth
                    border.color: Theme.border
                }
                Image {
                    id: shown
                    anchors.horizontalCenter: parent.horizontalCenter
                    y: Theme.space2
                    width: cell.item.kind === "background" ? parent.width - 2 * Theme.space2 : Theme.rowTall
                    height: Theme.rowTall
                    visible: source.toString() !== ""
                    source: root.picture(cell.item)
                    sourceSize: cell.item.path ? Qt.size(Theme.rowTall * 2, Theme.rowTall * 2) : undefined
                    fillMode: cell.item.kind === "background" ? Image.PreserveAspectCrop : Image.PreserveAspectFit
                    asynchronous: true
                }
                Icon {
                    visible: !shown.visible
                    anchors.centerIn: shown
                    name: root.glyphs[cell.item.kind] || "package"
                }
                Txt {
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: Theme.space1
                    x: Theme.space1
                    width: parent.width - 2 * Theme.space1
                    text: cell.item.name
                    small: true
                    horizontalAlignment: Text.AlignHCenter
                }
            }
            IconBtn {
                id: listen
                visible: cell.sounds && cell.item.own !== true
                anchors.left: parent.left
                anchors.top: parent.top
                icon: root.heard === cell.item.key ? "square" : "play"
                name: (root.heard === cell.item.key ? qsTr("Stop %1") : qsTr("Listen to %1")).arg(cell.item.name)
                onActivated: root.hear(cell.item)
            }
            IconBtn {
                id: keep
                visible: cell.item.own !== true
                anchors.right: parent.right
                anchors.top: parent.top
                icon: "star"
                name: qsTr("Keep %1 as a favourite").arg(cell.item.name)
                checkable: true
                follows: cell.item.favourite === true
                onToggled: on => {
                    root.run("set_favourite", { key: cell.item.key, on: on })
                    root.look()
                }
            }
        }
    }
    EmptyState {
        visible: root.items.length === 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        icon: root.kind === "favourite" ? "star" : "search"
        title: root.kind === "own" && root.folders.length === 0 ? qsTr("Your own files, always at hand")
               : root.kind === "favourite" && search.text === "" ? qsTr("No favourites yet") : qsTr("Nothing found")
        hint: root.kind === "own" && root.folders.length === 0 ? qsTr("Choose a folder with sounds, pictures or videos you use often. It stays where it is.")
              : root.kind === "favourite" && search.text === "" ? qsTr("The star on an entry keeps it here.") : qsTr("Try another word.")
    }
    Repeater {
        model: root.kind === "own" ? root.folders : []
        RowLayout {
            id: folder
            required property string modelData
            Layout.fillWidth: true
            Txt { Layout.fillWidth: true; text: folder.modelData; textFormat: Text.PlainText; muted: true; small: true; elide: Text.ElideMiddle }
            IconBtn {
                icon: "x"
                name: qsTr("Stop showing %1").arg(folder.modelData)
                onActivated: {
                    root.run("set_library_folder", { folder: folder.modelData, on: false })
                    root.look()
                }
            }
        }
    }
    Btn {
        visible: root.kind === "own" && root.canFolder
        Layout.fillWidth: true
        icon: "folder-plus"
        text: qsTr("Add a folder")
        onActivated: root.folderRequested()
    }
}
