import QtQuick
import QtQuick.Layouts

// The media pool: import, the project's assets and (off the phone) the recent projects.
// Desktop and tablet: tap selects, double tap or "Add selected" adds, dragging onto the timeline
// drops. Phone: a tap adds the clip at the playhead, and the pool is a three-column grid.
// Properties: assets, selectedId, recent, exportStatus, canSaveAs.
// Signals: importRequested(), saveAsRequested(), assetSelected(id), assetAdded(id),
//   assetDropped(id, x, y), recentOpened(path), exportCancelRequested().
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
    property bool canSaveAs: false
    signal importRequested
    signal includedImported(string key)
    signal saveAsRequested
    signal assetSelected(string id)
    signal assetAdded(string id)
    signal assetDropped(string id, real x, real y)
    signal recentOpened(string path)
    signal exportCancelRequested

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
            text: "Save as"
            icon: "save"
            name: "Save project as"
            enabled: root.canSaveAs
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
        delegate: Btn {
            required property var modelData
            Layout.fillWidth: true
            visible: modelData.exists
            text: modelData.folder !== "" && modelData.folder !== modelData.name
                  ? modelData.name + " (" + modelData.folder + ")" : modelData.name
            name: "Open recent project " + text
            onActivated: root.recentOpened(modelData.path)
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
        model: root.assets
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        Accessible.name: "Media assets"
        delegate: MediaCell {
            required property var modelData
            width: GridView.view.cellWidth - Theme.space1
            height: GridView.view.cellHeight - Theme.space1
            selected: !Theme.phone && String(modelData.id) === root.selectedId
            addable: Theme.phone
            source: modelData.poster || ""
            kind: modelData.kind
            title: modelData.name
            duration: modelData.duration
            missing: modelData.missing
            onActivated: Theme.phone ? root.assetAdded(String(modelData.id)) : root.assetSelected(String(modelData.id))
            onOpened: root.assetAdded(String(modelData.id))
            onDragStarted: root.assetSelected(String(modelData.id))
            onDragDropped: (x, y) => root.assetDropped(String(modelData.id), x, y)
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
        visible: !Theme.phone
        text: "Add selected to timeline"
        icon: "plus"
        name: "Add selected media to timeline"
        enabled: root.selectedId !== ""
        onActivated: root.assetAdded(root.selectedId)
    }
}
