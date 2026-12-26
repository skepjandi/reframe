import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

// The media pool: import, the project's assets and (off the phone) the recent projects.
// Desktop and tablet: tap selects, double tap or "Add selected" adds, dragging onto the timeline
// drops. Phone: a tap adds the clip at the playhead, and the pool is a three-column grid.
// Properties: assets, selectedId, recent, exportStatus, importStatus.
// Signals: importRequested(), saveAsRequested(), assetSelected(id), assetAdded(id),
//   assetDropped(id, x, y), assetRemoveRequested(id), assetActionRequested(id, action) ("sticker" |
//   "look" | "captions" | "credit"), libraryRequested(), recentOpened(path), recentForgotten(path), exportCancelRequested(),
//   importCancelRequested().
ColumnLayout {
    id: root
    property var assets: []
    property string selectedId: ""
    property var selectedIds: selectedId === "" ? [] : [selectedId]
    onSelectedIdChanged: {
        if (selectedIds.length === 0 || selectedIds.indexOf(selectedId) < 0)
            selectedIds = selectedId === "" ? [] : [selectedId]
    }
    property var recent: []
    property string openProject: ""
    property var exportStatus: ({ state: "idle", fraction: 0 })
    property alias gridView: mediaGrid
    property alias addSelectedButton: addSelectedBtn
    readonly property int recentProjectCount: recentProjects.count
    property alias importButton: importButton
    signal importRequested
    signal libraryRequested
    property bool library: false // projects are kept in the app's storage, not in chosen folders
    signal saveAsRequested
    signal assetSelected(string id, var ids)
    signal assetAdded(string id, var ids)
    signal assetDropped(var ids, real x, real y)
    signal assetRemoveRequested(string id)
    signal assetActionRequested(string id, string action)
    signal recentOpened(string path)
    signal recentForgotten(string path)
    function _select(id, modifiers) {
        var ids = root.selectedIds.slice()
        var at = ids.indexOf(id)
        if (modifiers & (Qt.ControlModifier | Qt.MetaModifier)) {
            if (at >= 0) ids.splice(at, 1)
            else ids.push(id)
        } else if (modifiers & Qt.ShiftModifier) {
            var anchor = root.assets.findIndex(function (asset) { return String(asset.id) === root.selectedId })
            var target = root.assets.findIndex(function (asset) { return String(asset.id) === id })
            if (anchor < 0) ids = [id]
            else {
                ids = []
                for (var i = Math.min(anchor, target); i <= Math.max(anchor, target); i++)
                    ids.push(String(root.assets[i].id))
            }
        } else ids = [id]
        ids.sort(function (a, b) {
            var ai = root.assets.findIndex(function (asset) { return String(asset.id) === a })
            var bi = root.assets.findIndex(function (asset) { return String(asset.id) === b })
            return ai - bi
        })
        root.selectedIds = ids
        // the one the host works with: what was clicked, unless that took it out
        root.assetSelected(ids.indexOf(id) >= 0 ? id : ids.length ? ids[ids.length - 1] : "", ids)
    }
    readonly property var _noAsset: ({ id: "", kind: "video", name: "", duration: 0, missing: false, poster: "",
                                       uses: 0, has_audio: false })
    function _cellMenu(asset) {
        // A font is chosen in the settings of a text, so there is nothing to add.
        var menu = asset.kind === "font" ? []
                 : asset.kind === "lut" ? [{ action: "look", label: qsTr("Apply look to the selected clip"), icon: "pipette" }]
                 : [{ action: "add", label: qsTr("Add to timeline"), icon: "plus" }]
        if (asset.kind === "image" || asset.kind === "video")
            menu.push({ action: "sticker", label: qsTr("Add as sticker"), icon: "sticker" })
        if (asset.has_audio)
            menu.push({ action: "captions", label: qsTr("Create captions from speech"), icon: "captions" })
        if (asset.kind !== "lut" && asset.kind !== "font")
            menu.push({ action: "credit", label: qsTr("Source and licence"), icon: "file-text" })
        if (menu.length)
            menu.push({ separator: true })
        return menu.concat([{ action: "remove", label: qsTr("Remove from project"), icon: "trash", danger: true, enabled: asset.uses === 0 }])
    }
    signal exportCancelRequested
    property var importStatus: ({ state: "idle", fraction: 0, name: "", file: 0, files: 0 })
    signal importCancelRequested

    spacing: Theme.space2

    Flow {
        Layout.fillWidth: true
        spacing: Theme.space2
        Btn {
            id: importButton
            visible: root.assets.length > 0
            text: Theme.phone ? qsTr("Import from device") : qsTr("Import media")
            icon: "plus"
            name: qsTr("Import media")
            onActivated: root.importRequested()
        }
        Btn {
            visible: !Theme.phone
            text: root.library ? qsTr("Save a copy") : qsTr("Save as")
            icon: "save"
            name: root.library ? qsTr("Save a copy of the project") : qsTr("Save project as")
            onActivated: root.saveAsRequested()
        }
        Btn {
            // elsewhere it is one of the tools
            visible: Theme.phone || root.assets.length === 0
            text: qsTr("Library")
            icon: "package"
            name: qsTr("Browse the library that comes with Reframe")
            onActivated: root.libraryRequested()
        }
    }
    Progress {
        objectName: "importProgress"
        visible: root.importStatus.state === "running"
        Layout.fillWidth: true
        value: root.importStatus.fraction
        label: root.importStatus.files > 1 ? qsTr("Importing %1 of %2").arg(root.importStatus.file).arg(root.importStatus.files)
                                           : qsTr("Importing %1").arg(root.importStatus.name)
        cancellable: true
        onCanceled: root.importCancelRequested()
    }
    Progress {
        visible: root.exportStatus.state === "running"
        Layout.fillWidth: true
        value: root.exportStatus.fraction
        label: qsTr("Exporting")
        cancellable: true
        onCanceled: root.exportCancelRequested()
    }
    Txt {
        visible: !Theme.phone && root.assets.length === 0 && root.recent.length > 0
        text: qsTr("Recent projects")
        small: true
        muted: true
    }
    Repeater {
        id: recentProjects
        model: !Theme.phone && root.assets.length === 0
               ? root.recent.filter(function (item) { return item.path !== root.openProject }).slice(0, 3) : []
        delegate: RowLayout {
            id: recentRow
            required property var modelData
            readonly property string label: modelData.folder !== "" && modelData.folder !== modelData.name
                  ? modelData.name + " (" + modelData.folder + ")" : modelData.name
            Layout.fillWidth: true
            spacing: Theme.space1
            Btn {
                Layout.fillWidth: true
                enabled: recentRow.modelData.exists
                text: recentRow.modelData.exists ? recentRow.label : qsTr("%1 (not found)").arg(recentRow.label)
                name: qsTr("Open recent project %1").arg(recentRow.label)
                onActivated: root.recentOpened(recentRow.modelData.path)
            }
            IconBtn {
                icon: "x"
                name: qsTr("Remove %1 from recent projects").arg(recentRow.label)
                onActivated: root.recentForgotten(recentRow.modelData.path)
            }
        }
    }
    GridView {
        id: mediaGrid
        objectName: "media-grid"
        Layout.fillWidth: true
        Layout.fillHeight: true
        visible: root.assets.length > 0
        readonly property int columns: Theme.phone ? 3 : Math.max(1, Math.floor(width / (Theme.touch ? 144 : 128)))
        cellWidth: Math.floor((width - (Theme.touch ? 0 : bar.gridGutter(root.assets.length, columns, _rowHeight, height))) / columns)
        readonly property real _rowHeight: Theme.touch ? 120 : 104 // not on a phone, where it follows from the width
        cellHeight: Theme.phone ? cellWidth + Theme.controlCompact + Theme.space1 : _rowHeight
        model: root.assets.length  // cells are kept by position, so a new poster does not end a drag
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        Controls.ScrollBar.vertical: ThemedScrollBar { id: bar }
        Accessible.name: qsTr("Media assets")
        delegate: MediaCell {
            id: cell
            required property int index
            readonly property var modelData: root.assets[index] || root._noAsset
            width: GridView.view.cellWidth - Theme.space1
            height: GridView.view.cellHeight - Theme.space1
            selected: !Theme.phone && root.selectedIds.indexOf(String(modelData.id)) >= 0
            addable: Theme.phone
            source: modelData.poster || ""
            kind: modelData.kind
            title: modelData.made_by ? qsTr("Generated: %1").arg(modelData.name) : modelData.name
            duration: modelData.duration
            missing: modelData.missing
            onActivated: {
                var id = String(modelData.id)
                if (Theme.phone) root.assetAdded(id, [id])
                else root._select(id, heldKeys)
            }
            onOpened: {
                var ids = root.selectedIds.indexOf(String(modelData.id)) >= 0 ? root.selectedIds : [String(modelData.id)]
                root.assetAdded(String(modelData.id), ids)
            }
            onDragStarted: {
                if (root.selectedIds.indexOf(String(modelData.id)) < 0)
                    root._select(String(modelData.id), 0)
                root.assetSelected(String(modelData.id), root.selectedIds)
            }
            onDragDropped: (x, y) => root.assetDropped(root.selectedIds, x, y)
            Keys.onPressed: event => {
                if (event.key === Qt.Key_A && (event.modifiers & (Qt.ControlModifier | Qt.MetaModifier))) {
                    root.selectedIds = root.assets.map(function (asset) { return String(asset.id) })
                    root.assetSelected(root.selectedIds[0], root.selectedIds)
                } else if (event.key === Qt.Key_Menu) {
                    var at = cell.mapToItem(null, cell.width / 2, cell.height / 2)
                    cellMenu.open(at.x, at.y)
                } else if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace) {
                    root.assetRemoveRequested(String(cell.modelData.id))
                } else {
                    return
                }
                event.accepted = true
            }
            ContextMenu {
                id: cellMenu
                target: cell
                name: cell.modelData.name
                model: root._cellMenu(cell.modelData)
                onTriggered: (index, entry) => {
                    var id = String(cell.modelData.id)
                    if (entry.action === "add") {
                        var ids = root.selectedIds.indexOf(id) >= 0 ? root.selectedIds : [id]
                        root.assetAdded(id, ids)
                    }
                    else if (entry.action === "remove") root.assetRemoveRequested(id)
                    else root.assetActionRequested(id, entry.action)
                }
            }
        }
    }
    EmptyState {
        visible: root.assets.length === 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        icon: "film"
        title: qsTr("No media yet")
        hint: qsTr("Import videos, photos or audio from this device.")
        Btn {
            text: qsTr("Import media")
            icon: "plus"
            variant: "primary"
            name: qsTr("Import media from empty state")
            onActivated: root.importRequested()
        }
    }
    Btn {
        id: addSelectedBtn
        visible: !Theme.phone && root.assets.length > 0
        text: qsTr("Add selected to timeline")
        icon: "plus"
        name: qsTr("Add selected media to timeline")
        enabled: root.selectedIds.length > 0
        onActivated: root.assetAdded(root.selectedIds[0], root.selectedIds)
    }
}
