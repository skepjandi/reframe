import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// The editor chrome: top bar, tool rail, media / tool panel, player, details and timeline,
// arranged for the layout class of the window (LayoutClass, from the width):
//   desktop  tool rail | tool panel | player | details over the timeline
//   tablet   collapsed rail | tabbed panel (tool, details) | player over the timeline
//   phone    its own chrome (top bar, edge-to-edge player, transport, timeline) over a bottom toolbar
//            that follows the selection: the tools when nothing is selected, the clip's actions and
//            tools when a clip is. A tool opens its panel docked under the timeline, so the player
//            and the clip stay visible. The phone turns to two columns when it is wider than tall.
// The host supplies `toolSlots`, `mediaSlot`, `detailsSlot` and `stageSlot`.
// Properties: projectName, canExport/canUndo/canRedo, tracks, markers, selection, playhead, duration,
//   pixelsPerSecond, snapping, fpsNum, fpsDen, playing, aspect, tool, tools; `timeline` and `player`
//   expose the views, `toolPanel` the phone's docked panel, `toasts` the toast host.
// Signals: new/open/save/save-as/export, undo/redo, playToggled(bool), seekRequested(ticks),
//   stepFramesRequested(frames), toolPicked(id), renameRequested(name), duplicateRequested(),
//   backRequested() (the phone's way back to the projects), updatesRequested() (the "Check for
//   updates" menu entry, shown when updatesSupported), shortcutRebindRequested(action, keys) and
//   shortcutsResetRequested (the host runs the keymap actions). Global keys dispatch against
//   `keySequences` (the session's keymap snapshot): play, undo, redo, export and the shortcut
//   sheet. The phone's Back key closes the panel, then leaves for the projects.
FocusScope {
    id: root
    property string projectName: "Untitled"
    // the canvas in words, under the name in the phone's top bar ("1080 × 1920 · 30 fps")
    property string canvasSummary: ""
    property bool canExport: false
    // the export in flight ({state, fraction}); the top bar shows its progress on every tool
    property var exportStatus: ({ state: "idle", fraction: 0 })
    signal exportCancelRequested
    property bool canSaveAs: false
    property bool canUndo: false
    property bool canRedo: false
    property bool updatesSupported: false
    property var tracks: []
    property var markers: []
    property real playhead: 0
    property real pixelsPerSecond: 80
    property bool snapping: true
    property var selection: []
    property real duration: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property bool playing: false
    property real aspect: 9 / 16
    property bool stageEmpty: true
    property string tool: "media"
    property var tools: [
        { id: "media", icon: "folder", label: "Media" },
        { id: "audio", icon: "audio-lines", label: "Audio" },
        { id: "text", icon: "type", label: "Text" },
        { id: "stickers", icon: "sticker", label: "Stickers" },
        { id: "effects", icon: "sparkles", label: "Effects" },
        { id: "transitions", icon: "split", label: "Transitions" },
        { id: "animations", icon: "wand-sparkles", label: "Animations" },
        { id: "filters", icon: "blend", label: "Filters" },
        { id: "mask", icon: "vector-square", label: "Mask" },
        { id: "chroma", icon: "droplet", label: "Chroma key" },
        { id: "canvas", icon: "ratio", label: "Canvas" },
        { id: "adjust", icon: "sliders-horizontal", label: "Adjust" },
        { id: "captions", icon: "captions", label: "Captions" },
        { id: "teleprompter", icon: "monitor-play", label: "Prompter" },
        { id: "smart", icon: "sparkles", label: "Smart tools" }
    ]
    property var toolSlots: ({})
    // The keymap the global keys dispatch against (id -> sequences, the `shortcuts` snapshot's
    // `bindings`; the defaults keep the shell working on its own), and the groups the shortcut
    // sheet lists. Signals: shortcutRebindRequested(action, keys), shortcutsResetRequested —
    // the host runs the keymap actions.
    property var keySequences: ({ play: ["Space"], undo: ["Ctrl+Z"], redo: ["Ctrl+Shift+Z"],
                                 export: ["Ctrl+E"], sheet: ["Question"] })
    property var shortcutGroups: []
    property string shortcutConflictWarning: ""
    signal shortcutRebindRequested(string action, string keys)
    signal shortcutsResetRequested
    property Component mediaSlot: null
    property Component detailsSlot: null
    property Component stageSlot: null
    property alias timeline: timelineView
    property alias player: playerFrame
    property alias toasts: toastHost
    property alias toolPanel: dockedPanel
    readonly property bool hasSelection: timelineView.selection.length > 0
    // the first selected clip (the phone's toolbar adapts to its kind), or null
    readonly property var selectedClip: {
        if (!hasSelection)
            return null
        var hit = TimelineMath.find(tracks, timelineView.selection[0])
        return hit ? hit.clip : null
    }
    readonly property bool landscape: width > height
    readonly property real _safeBottom: SafeArea.margins.bottom
    readonly property string layoutClass: LayoutClass.name
    signal newRequested
    signal openRequested
    signal saveRequested
    signal saveAsRequested
    signal exportRequested
    signal undoRequested
    signal redoRequested
    signal playToggled(bool playing)
    signal seekRequested(real ticks)
    signal stepFramesRequested(int frames)
    signal importRequested
    signal toolPicked(string id)
    signal renameRequested(string name)
    signal duplicateRequested
    signal backRequested
    signal updatesRequested


    // the actions and tools of the selected clip, by its kind (the phone's toolbar when a clip is
    // selected); the first entry steps back to the tools
    readonly property var clipTools: {
        var kind = selectedClip ? selectedClip.kind : "video"
        var audio = kind === "audio"
        var picture = kind !== "audio"
        var media = kind === "video" || kind === "audio" || kind === "image"
        var list = [{ id: "back", icon: "chevron-left", label: "Tools" },
                    { id: "split", icon: "scissors", label: "Split" }]
        if (!audio)
            list.push({ id: "adjust", icon: "sliders-horizontal", label: "Adjust" })
        if (media)
            list.push({ id: "speed", icon: "gauge", label: "Speed" })
        if (kind === "video" || audio)
            list.push({ id: "volume", icon: "volume-2", label: "Volume" })
        if (picture) {
            list.push({ id: "filters", icon: "blend", label: "Filters" })
            list.push({ id: "effects", icon: "sparkles", label: "Effects" })
            list.push({ id: "transitions", icon: "split", label: "Transitions" })
            list.push({ id: "animations", icon: "wand-sparkles", label: "Animations" })
            list.push({ id: "mask", icon: "vector-square", label: "Mask" })
            list.push({ id: "chroma", icon: "droplet", label: "Chroma key" })
        }
        list.push({ id: "duplicate", icon: "copy", label: "Duplicate" })
        list.push({ id: "delete", icon: "trash", label: "Delete" })
        return list
    }
    function toolLabel(id) {
        var all = tools.concat(clipTools)
        for (var i = 0; i < all.length; i++)
            if (all[i].id === id)
                return all[i].label
        return ""
    }
    function pickPhoneTool(id) {
        if (id === "back") {
            timelineView.select([])
        } else if (id === "split") {
            timelineView.splitAt(timelineView.playhead)
        } else if (id === "delete") {
            timelineView.deleteRequested(timelineView.selection.slice())
        } else if (id === "duplicate") {
            root.duplicateRequested()
        } else {
            root.tool = id
            root.toolPicked(id)
            dockedPanel.open()
        }
    }
    function projectMenuPicked(id) {
        if (id === "new") root.newRequested()
        else if (id === "open") root.openRequested()
        else if (id === "save") root.saveRequested()
        else if (id === "saveas") root.saveAsRequested()
        else if (id === "snap") timelineView.snapping = !timelineView.snapping
        else if (id === "fit") timelineView.zoomToFit()
        else if (id === "canvas") {
            root.tool = "canvas"
            root.toolPicked("canvas")
            dockedPanel.open()
        } else if (id === "shortcuts") shortcuts.open()
        else if (id === "updates") root.updatesRequested()
    }
    function openRename() {
        renameField.text = root.projectName
        renameDialog.open()
    }

    Binding {
        target: LayoutClass
        property: "windowWidth"
        value: root.width
    }
    focus: true
    Keys.onPressed: event => {
        var id = KeyMatch.action(root.keySequences, event.key, event.modifiers)
        if (id === "play") root.playToggled(!root.playing)
        else if (id === "undo") root.undoRequested()
        else if (id === "redo") root.redoRequested()
        else if (id === "export") root.exportRequested()
        else if (id === "sheet") shortcuts.open()
        else if (event.key === Qt.Key_Back && dockedPanel.opened) dockedPanel.close()
        else if (event.key === Qt.Key_Back && Theme.phone) root.backRequested()
        else return
        event.accepted = true
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.ground
    }

    readonly property Component toolPanelSlot: toolSlots[tool] !== undefined ? toolSlots[tool] : mediaSlot

    PlayerFrame {
        id: playerFrame
        parent: Theme.phone ? phonePlayerHost : deskPlayerHost
        anchors.fill: parent
        aspect: root.aspect
        playing: root.playing
        position: root.playhead
        duration: root.duration
        fpsNum: root.fpsNum
        fpsDen: root.fpsDen
        stageEmpty: root.stageEmpty
        keySequences: root.keySequences
        compact: Theme.phone
        onPlayToggled: p => root.playToggled(p)
        onSeekRequested: t => root.seekRequested(t)
        onStepRequested: n => root.stepFramesRequested(n)
        onImportRequested: root.importRequested()
        // the frame and its handles live in the fitted canvas rectangle, not over the transport below it
        Loader {
            x: playerFrame.stageRect.x
            y: playerFrame.stageRect.y
            width: playerFrame.stageRect.width
            height: playerFrame.stageRect.height
            sourceComponent: root.stageSlot
        }
    }

    // ---- the timeline with its toolbar ------------------------------------------------------------
    Item {
        id: timelineBox
        parent: Theme.phone ? phoneTimelineHost : deskTimelineHost
        anchors.fill: parent
        implicitHeight: Theme.trackHeight * 4 + Theme.rulerHeight + Theme.controlHeight + Theme.space4
        Rectangle {
            anchors.fill: parent
            radius: Theme.phone ? 0 : Theme.radius
            color: Theme.panel
            border.width: Theme.phone ? 0 : Theme.borderWidth
            border.color: Theme.border
        }
        Rectangle {  // the phone's timeline is a flat band: one rule above it
            visible: Theme.phone
            width: parent.width
            height: Theme.borderWidth
            color: Theme.border
        }
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: Theme.phone ? 0 : Theme.space1
            spacing: 0
            RowLayout {
                id: timelineTools
                visible: !Theme.phone
                Layout.fillWidth: true
                spacing: Theme.space1
                // Six 44 px controls plus a divider fit within the phone timeline action row.
                readonly property int toolSize: Theme.phone ? Theme.hitMinTouch : Theme.controlHeight
                IconBtn { size: timelineTools.toolSize; icon: "undo-2"; name: "Undo"; enabled: root.canUndo; onActivated: root.undoRequested() }
                IconBtn { size: timelineTools.toolSize; icon: "redo-2"; name: "Redo"; enabled: root.canRedo; onActivated: root.redoRequested() }
                Rectangle { Layout.alignment: Qt.AlignVCenter; width: Theme.borderWidth; height: Theme.iconSize; color: Theme.border }
                IconBtn { size: timelineTools.toolSize; icon: "scissors"; name: "Split at playhead"; onActivated: timelineView.splitAt(timelineView.playhead) }
                IconBtn {
                    size: timelineTools.toolSize
                    icon: "trash"
                    name: "Delete selection"
                    enabled: root.hasSelection
                    onActivated: timelineView.deleteRequested(timelineView.selection.slice())
                }
                IconBtn { size: timelineTools.toolSize; icon: "magnet"; name: "Snapping"; checkable: true; checked: timelineView.snapping
                          onToggled: v => timelineView.snapping = v }
                Item { Layout.fillWidth: true }
                IconBtn { icon: "minus"; name: "Zoom out"; visible: !Theme.phone; onActivated: timelineView.zoomBy(0.8) }
                IconBtn { icon: "plus"; name: "Zoom in"; visible: !Theme.phone; onActivated: timelineView.zoomBy(1.25) }
                IconBtn { size: timelineTools.toolSize; icon: "scan-line"; name: "Fit timeline"; onActivated: timelineView.zoomToFit() }
            }
            TimelineView {
                id: timelineView
                Layout.fillWidth: true
                Layout.fillHeight: true
                tracks: root.tracks
                markers: root.markers
                playhead: root.playhead
                duration: root.duration
                fpsNum: root.fpsNum
                fpsDen: root.fpsDen
                pixelsPerSecond: root.pixelsPerSecond
                snapping: root.snapping
                selection: root.selection
                keySequences: root.keySequences
            }
        }
    }

    // ---- top bar ----------------------------------------------------------------------------------
    RowLayout {
        id: topBar
        visible: !Theme.phone
        x: Theme.space2
        y: Theme.space2
        width: parent.width - 2 * Theme.space2
        height: Theme.controlHeight
        spacing: Theme.space2
        BrandMark { size: Theme.iconSize + Theme.space1 }
        Txt { text: "reframe"; font.weight: Font.DemiBold; font.pixelSize: Theme.fontSizeTitle; Accessible.ignored: true }

        // The project name is an editable, quiet ghost button.
        Btn {
            id: nameButton
            text: root.projectName
            icon: "pencil"
            name: "Rename project"
            tip: "Rename project"
            variant: "ghost"
            Layout.fillWidth: true
            Layout.minimumWidth: Theme.space6
            onActivated: root.openRename()
        }
        Progress {
            visible: root.exportStatus.state === "running"
            Layout.preferredWidth: Theme.space6 * 4
            value: root.exportStatus.fraction
            label: "Exporting"
            cancellable: true
            onCanceled: root.exportCancelRequested()
        }

        IconBtn {
            id: projectActionsButton
            icon: "menu"
            name: "More actions"
            onActivated: projectActions.openAt(projectActionsButton)
        }
        Btn {
            text: "Export"
            icon: "upload"
            variant: "primary"
            enabled: root.canExport
            onActivated: root.exportRequested()
        }
    }

    // ---- the three arrangements ---------------------------------------------------------------------
    // The pieces are parented into whichever arrangement is current, so each exists once.
    Item {
        id: body
        visible: !Theme.phone
        x: Theme.space2
        y: topBar.y + topBar.height + Theme.space2
        width: parent.width - 2 * Theme.space2
        height: parent.height - y - Theme.space2

        // desktop and tablet
        SplitPane {
            id: vertical
            visible: !Theme.phone
            anchors.fill: parent
            orientation: Qt.Vertical
            storeKey: "shell.vertical"
            name: "Timeline divider"
            SplitPane {
                id: top
                SplitView.fillHeight: true
                SplitView.minimumHeight: 160
                orientation: Qt.Horizontal
                storeKey: "shell.top." + LayoutClass.name
                name: "Panel divider"
                RowLayout {
                    SplitView.preferredWidth: top.stored(0, Theme.phone ? 0 : 360)
                    SplitView.minimumWidth: 220
                    spacing: Theme.space2
                    ToolRail {
                        id: rail
                        model: root.tools
                        selection: root.tool
                        collapsed: LayoutClass.tablet
                        Layout.fillHeight: true
                        onPicked: id => { root.tool = id; root.toolPicked(id) }
                    }
                    Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        TabStrip {
                            id: tabs
                            visible: LayoutClass.tablet
                            width: parent.width
                            model: [{ label: root.toolLabel(root.tool) }, { label: "Details" }]
                            name: "Panel tabs"
                        }
                        Item {
                            anchors.fill: parent
                            anchors.topMargin: tabs.visible ? tabs.height + Theme.space1 : 0
                            Panel {
                                anchors.fill: parent
                                visible: !LayoutClass.tablet || tabs.current === 0
                                title: root.toolLabel(root.tool)
                                SlotHost {
                                    slot: root.toolPanelSlot
                                    emptyTitle: root.toolLabel(root.tool)
                                    emptyHint: "Import media to begin"
                                }
                            }
                            Panel {
                                anchors.fill: parent
                                visible: LayoutClass.tablet && tabs.current === 1
                                title: "Details"
                                SlotHost {
                                    slot: root.detailsSlot
                                    emptyIcon: "sliders-horizontal"
                                    emptyTitle: root.hasSelection ? "Details" : "Nothing selected"
                                    emptyHint: root.hasSelection ? "" : "Select a clip to edit it"
                                }
                            }
                        }
                    }
                }
                Item {
                    SplitView.fillWidth: true
                    SplitView.minimumWidth: 240
                    Panel {
                        anchors.fill: parent
                        title: "Player"
                        Item {
                            id: deskPlayerHost
                            anchors.fill: parent
                            anchors.margins: Theme.space2
                        }
                    }
                }
                Item {
                    visible: LayoutClass.desktop
                    SplitView.preferredWidth: top.stored(2, 320)
                    SplitView.minimumWidth: LayoutClass.desktop ? 240 : 0
                    Panel {
                        anchors.fill: parent
                        title: "Details"
                        SlotHost {
                            slot: root.detailsSlot
                            emptyIcon: "sliders-horizontal"
                            emptyTitle: root.hasSelection ? "Details" : "Nothing selected"
                            emptyHint: root.hasSelection ? "" : "Select a clip to edit it"
                        }
                    }
                }
            }
            Item {
                id: deskTimelineHost
                SplitView.preferredHeight: vertical.stored(1, timelineBox.implicitHeight)
                SplitView.minimumHeight: timelineBox.implicitHeight * 0.6
            }
        }
    }

    // ---- phone arrangement ----------------------------------------------------------------------------
    // Top bar, then the player with its transport, then the timeline over the toolbar or the docked
    // panel. In landscape the player takes the left half and the editing column the right.
    GridLayout {
        id: phoneLayout
        visible: Theme.phone
        anchors.fill: parent
        anchors.leftMargin: root.SafeArea.margins.left
        anchors.rightMargin: root.SafeArea.margins.right
        columns: root.landscape ? 2 : 1
        rowSpacing: 0
        columnSpacing: 0

        PhoneTopBar {
            Layout.fillWidth: true
            Layout.columnSpan: root.landscape ? 2 : 1
            projectName: root.projectName
            summary: root.canvasSummary
            canExport: root.canExport
            onBackRequested: root.backRequested()
            onRenameRequested: root.openRename()
            onMoreRequested: projectActions.openAt(null)
            onExportRequested: root.exportRequested()
        }
        ColumnLayout {
            id: playerBox
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredWidth: root.landscape ? Math.round(phoneLayout.width * 0.46) : -1
            spacing: 0
            Item {
                id: phonePlayerHost
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: Theme.rowTall
            }
            PhoneTransport {
                Layout.fillWidth: true
                position: root.playhead
                duration: root.duration
                fpsNum: root.fpsNum
                fpsDen: root.fpsDen
                playing: root.playing
                canUndo: root.canUndo
                canRedo: root.canRedo
                onPlayToggled: p => root.playToggled(p)
                onUndoRequested: root.undoRequested()
                onRedoRequested: root.redoRequested()
            }
        }
        ColumnLayout {
            id: editBox
            Layout.fillWidth: true
            Layout.fillHeight: root.landscape
            Layout.preferredWidth: root.landscape ? Math.round(phoneLayout.width * 0.54) : -1
            Layout.preferredHeight: root.landscape ? -1 : phoneTimelineHost.preferredHeight + bottomArea.Layout.preferredHeight
            spacing: 0
            Item {
                id: phoneTimelineHost
                // rows of tracks shown: a panel below leaves two, the toolbar up to four
                readonly property int rows: dockedPanel.opened ? (root.height >= 760 ? 2 : 1) : Math.max(2, Math.min(4, root.tracks.length))
                readonly property real wanted: Theme.rulerHeight + rows * timelineView.trackPitch + Theme.trackGap
                property real preferredHeight: wanted
                Behavior on preferredHeight { NumberAnimation { duration: Theme.durationMed; easing.type: Theme.easing } }
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: Theme.rulerHeight + timelineView.trackPitch
            }
            Item {
                id: bottomArea
                readonly property real toolbarArea: Theme.toolbarHeight + root._safeBottom
                Layout.fillWidth: true
                Layout.preferredHeight: Math.max(toolbarArea, dockedPanel.height)
                Rectangle {
                    anchors.fill: parent
                    color: Theme.panel
                    Rectangle {
                        width: parent.width
                        height: Theme.borderWidth
                        color: Theme.border
                    }
                }
                ToolRail {
                    id: bottomRail
                    visible: !dockedPanel.opened
                    horizontal: true
                    sticky: false
                    model: root.hasSelection ? root.clipTools : root.tools
                    current: ""
                    name: "Tools"
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.topMargin: Theme.borderWidth
                    height: implicitHeight
                    onPicked: id => root.pickPhoneTool(id)
                }
                DockedPanel {
                    id: dockedPanel
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    panelHeight: root.landscape ? Math.round(root.height * 0.6) : Math.max(Theme.rowTall * 4, Math.min(Theme.rowTall * 6, Math.round(root.height * 0.4)))
                    title: root.toolLabel(root.tool)
                    SlotHost {
                        slot: root.toolPanelSlot
                        emptyTitle: root.toolLabel(root.tool)
                        emptyHint: "Import media to begin"
                    }
                }
            }
        }
    }
    ShortcutSheet {
        id: shortcuts
        popupType: Popup.Item
        groups: root.shortcutGroups
        conflictWarning: root.shortcutConflictWarning
        onRebindRequested: (action, keys) => root.shortcutRebindRequested(action, keys)
        onResetRequested: root.shortcutsResetRequested()
    }
    readonly property var updatesEntry: ({ id: "updates", label: "Check for updates", icon: "download" })
    PopupMenu {
        id: projectActions
        name: Theme.phone ? "Project" : "More actions"
        model: Theme.phone ? [
            { id: "canvas", label: "Canvas", icon: "ratio" },
            { id: "save", label: "Save project", icon: "save" },
            { id: "saveas", label: "Save project as", icon: "file-text", enabled: root.canSaveAs },
            { id: "snap", label: "Snapping", icon: "magnet", checked: timelineView.snapping },
            { id: "fit", label: "Fit timeline to screen", icon: "scan-line" },
            { id: "new", label: "New project", icon: "folder-plus" }
        ].concat(root.updatesSupported ? [updatesEntry] : []) : [
            { id: "new", label: "New project", icon: "folder-plus" },
            { id: "open", label: "Open project", icon: "folder-open" },
            { id: "save", label: "Save project", icon: "save" },
            { id: "saveas", label: "Save project as", icon: "file-text", enabled: root.canSaveAs },
            { id: "shortcuts", label: "Keyboard shortcuts", icon: "keyboard" }
        ].concat(root.updatesSupported ? [updatesEntry] : [])
        onTriggered: (index, entry) => root.projectMenuPicked(entry.id)
    }
    Modal {
        id: renameDialog
        title: "Rename project"
        acceptText: "Rename"
        onAboutToShow: renameField.forceActiveFocus()
        Field {
            id: renameField
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            name: "Project name"
            text: root.projectName
            onAccepted: {
                if (text !== "")
                    root.renameRequested(text)
                renameDialog.close()
            }
        }
    }
    ToastHost {
        id: toastHost
        anchors.fill: parent
        bottomInset: Theme.phone ? Theme.toolbarHeight + root._safeBottom : 0
    }
}
