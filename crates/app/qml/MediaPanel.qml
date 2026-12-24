import QtQuick
import QtQuick.Layouts

// The media pool: import, the project's assets and (off the phone) the recent projects.
// Desktop and tablet: tap selects, double tap or "Add selected" adds, dragging onto the timeline
// drops. Phone: a tap adds the clip at the playhead, and the pool is a three-column grid.
// Properties: assets, selectedId, recent, exportStatus, importStatus.
// Signals: importRequested(), saveAsRequested(), assetSelected(id), assetAdded(id),
//   assetDropped(id, x, y), assetRemoveRequested(id), assetActionRequested(id, action) ("sticker" |
//   "look" | "captions"), recentOpened(path), recentForgotten(path), exportCancelRequested(),
//   importCancelRequested().
ColumnLayout {
    id: root
    property var assets: []
    property var included: []
    property string selectedId: ""
    property string selectedPack: ""
    function includedPacks() {
        var packs = []
        var seen = {}
        for (var i = 0; i < included.length; i++) {
            var item = included[i]
            if (seen[item.pack])
                continue
            seen[item.pack] = true
            packs.push({ label: item.packName, key: item.pack, icon: item.icon })
        }
        return packs
    }
    function packName() {
        for (var i = 0; i < included.length; i++)
            if (included[i].pack === selectedPack)
                return included[i].packName
        return "Included assets"
    }
    function assetsInPack() {
        return included.filter(function (item) { return item.pack === selectedPack })
    }
    property var recent: []
    property var exportStatus: ({ state: "idle", fraction: 0 })
    signal importRequested
    signal includedImported(string key)
    property bool library: false // projects are kept in the app's storage, not in chosen folders
    signal saveAsRequested
    signal assetSelected(string id)
    signal assetAdded(string id)
    signal assetDropped(string id, real x, real y)
    signal assetRemoveRequested(string id)
    signal assetActionRequested(string id, string action)
    signal recentOpened(string path)
    signal recentForgotten(string path)
    readonly property var _noAsset: ({ id: "", kind: "video", name: "", duration: 0, missing: false, poster: "",
                                       uses: 0, has_audio: false })
    function _cellMenu(asset) {
        // A font is chosen in the settings of a text, so there is nothing to add.
        var menu = asset.kind === "font" ? []
                 : asset.kind === "lut" ? [{ action: "look", label: "Apply look to the selected clip", icon: "pipette" }]
                 : [{ action: "add", label: "Add to timeline", icon: "plus" }]
        if (asset.kind === "image" || asset.kind === "video")
            menu.push({ action: "sticker", label: "Add as sticker", icon: "sticker" })
        if (asset.has_audio)
            menu.push({ action: "captions", label: "Create captions from speech", icon: "captions" })
        if (menu.length)
            menu.push({ separator: true })
        return menu.concat([{ action: "remove", label: "Remove from project", icon: "trash", danger: true, enabled: asset.uses === 0 }])
    }
    signal exportCancelRequested
    property var importStatus: ({ state: "idle", fraction: 0, name: "", file: 0, files: 0 })
    signal importCancelRequested

    spacing: Theme.space2

    Flow {
        Layout.fillWidth: true
        spacing: Theme.space2
        visible: !Theme.phone || root.assets.length > 0 || root.included.length > 0
        Btn {
            text: Theme.phone ? "Import from device" : "Import media"
            icon: "plus"
            name: "Import media"
            onActivated: root.importRequested()
        }
        Btn {
            visible: !Theme.phone
            text: root.library ? "Save a copy" : "Save as"
            icon: "save"
            name: root.library ? "Save a copy of the project" : "Save project as"
            onActivated: root.saveAsRequested()
        }
        Btn {
            id: includedButton
            visible: root.included.length > 0
            text: Theme.phone ? "Included" : "Included with Reframe"
            icon: "package"
            name: "Browse assets included with Reframe"
            onActivated: includedMenu.openAt(this)
        }
    }
    PopupMenu {
        id: includedMenu
        name: "Included with Reframe"
        model: root.includedPacks()
        onTriggered: (index, entry) => {
            root.selectedPack = entry.key
            includedAssetsMenu.openAt(includedButton)
        }
    }
    PopupMenu {
        id: includedAssetsMenu
        name: root.packName()
        model: root.assetsInPack().map(function (item) {
            return { label: item.name, icon: item.icon, key: item.key }
        })
        onTriggered: (index, entry) => root.includedImported(entry.key)
    }
    Progress {
        objectName: "importProgress"
        visible: root.importStatus.state === "running"
        Layout.fillWidth: true
        value: root.importStatus.fraction
        label: root.importStatus.files > 1 ? "Importing " + root.importStatus.file + " of " + root.importStatus.files
                                           : "Importing " + root.importStatus.name
        cancellable: true
        onCanceled: root.importCancelRequested()
    }
    Progress {
        visible: root.exportStatus.state === "running"
        Layout.fillWidth: true
        value: root.exportStatus.fraction
        label: "Exporting"
        cancellable: true
        onCanceled: root.exportCancelRequested()
    }
    Txt {
        visible: !Theme.phone && root.recent.length > 0
        text: "Recent projects"
        small: true
        muted: true
    }
    Repeater {
        model: Theme.phone ? [] : root.recent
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
                text: recentRow.modelData.exists ? recentRow.label : recentRow.label + " (not found)"
                name: "Open recent project " + recentRow.label
                onActivated: root.recentOpened(recentRow.modelData.path)
            }
            IconBtn {
                icon: "x"
                name: "Remove " + recentRow.label + " from recent projects"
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
        cellWidth: Math.floor(width / columns)
        cellHeight: Theme.phone ? cellWidth + Theme.controlCompact + Theme.space1 : (Theme.touch ? 120 : 104)
        model: root.assets.length  // cells are kept by position, so a new poster does not end a drag
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        Accessible.name: "Media assets"
        delegate: MediaCell {
            id: cell
            required property int index
            readonly property var modelData: root.assets[index] || root._noAsset
            width: GridView.view.cellWidth - Theme.space1
            height: GridView.view.cellHeight - Theme.space1
            selected: !Theme.phone && String(modelData.id) === root.selectedId
            addable: Theme.phone
            source: modelData.poster || ""
            kind: modelData.kind
            title: modelData.made_by ? "Generated: " + modelData.name : modelData.name
            duration: modelData.duration
            missing: modelData.missing
            onActivated: Theme.phone ? root.assetAdded(String(modelData.id)) : root.assetSelected(String(modelData.id))
            onOpened: root.assetAdded(String(modelData.id))
            onDragStarted: root.assetSelected(String(modelData.id))
            onDragDropped: (x, y) => root.assetDropped(String(modelData.id), x, y)
            Accessible.description: "Open the menu for more actions"
            Keys.onPressed: event => {
                if (event.key === Qt.Key_Menu) {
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
                    if (entry.action === "add") root.assetAdded(id)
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
        title: "No media yet"
        hint: "Import videos, photos or audio from this device."
        Btn {
            text: "Import media"
            icon: "plus"
            variant: "primary"
            name: "Import media from empty state"
            onActivated: root.importRequested()
        }
    }
    Btn {
        visible: !Theme.phone && root.assets.length > 0
        text: "Add selected to timeline"
        icon: "plus"
        name: "Add selected media to timeline"
        enabled: root.selectedId !== ""
        onActivated: root.assetAdded(root.selectedId)
    }
}
