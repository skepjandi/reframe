import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// The editor chrome: top bar, tool rail, media / tool panel, player, details and timeline,
// arranged for the layout class of the window (LayoutClass, from the width):
//   desktop  tool rail | tool panel | player | details over the timeline
//   tablet   collapsed rail | tabbed panel (tool, details) | player over the timeline
//   phone    player over the timeline, a bottom toolbar of tools; panels open as bottom sheets
// The host supplies `toolSlots`, `mediaSlot`, `detailsSlot` and `stageSlot`.
// Properties: projectName, canExport/canUndo/canRedo, tracks, markers, selection, playhead, duration,
//   pixelsPerSecond, snapping, fpsNum, fpsDen, playing, aspect, tool, tools; `timeline` and `player`
//   expose the views, `sheet` the phone's bottom panel, `toasts` the toast host.
// Signals: new/open/save/save-as/export, undo/redo, playToggled(bool), seekRequested(ticks),
//   stepFramesRequested(frames), toolPicked(id), renameRequested(name). Global keys: Space play,
//   Ctrl+Z / Ctrl+Shift+Z, Ctrl+E export, ? shortcut sheet.
FocusScope {
    id: root
    property string projectName: "Untitled"
    property bool canExport: false
    property bool canSaveAs: false
    property bool canUndo: false
    property bool canRedo: false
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
        { id: "filters", icon: "blend", label: "Filters" },
        { id: "adjust", icon: "sliders-horizontal", label: "Adjust" },
        { id: "captions", icon: "captions", label: "Captions" }
    ]
    property var toolSlots: ({})
    property Component mediaSlot: null
    property Component detailsSlot: null
    property Component stageSlot: null
    property alias timeline: timelineView
    property alias player: playerFrame
    property alias toasts: toastHost
    property alias sheet: panelSheet
    readonly property bool hasSelection: timelineView.selection.length > 0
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
    signal renameRequested(string name)

    function toolLabel(id) {
        for (var i = 0; i < tools.length; i++)
            if (tools[i].id === id)
                return tools[i].label
        return ""
    }
    function openSheet() {
        if (Theme.phone)
            panelSheet.open()
    }

    Binding {
        target: LayoutClass
        property: "windowWidth"
        value: root.width
    }
    focus: true
    Keys.onPressed: event => {
        var cmd = (event.modifiers & (Qt.ControlModifier | Qt.MetaModifier)) !== 0
        if (event.key === Qt.Key_Space) root.playToggled(!root.playing)
        else if (event.key === Qt.Key_Z && cmd && (event.modifiers & Qt.ShiftModifier)) root.redoRequested()
        else if (event.key === Qt.Key_Z && cmd) root.undoRequested()
        else if (event.key === Qt.Key_E && cmd) root.exportRequested()
        else if (event.key === Qt.Key_Question || (event.key === Qt.Key_Slash && (event.modifiers & Qt.ShiftModifier))) shortcuts.open()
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
        onPlayToggled: p => root.playToggled(p)
        onSeekRequested: t => root.seekRequested(t)
        onStepRequested: n => root.stepFramesRequested(n)
        onImportRequested: root.importRequested()
        Loader { anchors.fill: parent; sourceComponent: root.stageSlot }
    }

    // ---- the timeline with its toolbar ------------------------------------------------------------
    Item {
        id: timelineBox
        parent: Theme.phone ? phoneTimelineHost : deskTimelineHost
        anchors.fill: parent
        implicitHeight: Theme.trackHeight * 4 + Theme.rulerHeight + Theme.controlHeight + Theme.space4
        Rectangle {
            anchors.fill: parent
            radius: Theme.radius
            color: Theme.panel
            border.width: Theme.borderWidth
            border.color: Theme.border
        }
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: Theme.space1
            spacing: 0
            RowLayout {
                id: timelineTools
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
                onSeekRequested: t => root.seekRequested(t)
            }
        }
    }

    // ---- top bar ----------------------------------------------------------------------------------
    RowLayout {
        id: topBar
        x: Theme.space2
        y: Theme.space2
        width: parent.width - 2 * Theme.space2
        height: Theme.controlHeight
        spacing: Theme.space2
        BrandMark { size: Theme.iconSize + Theme.space1 }
        Txt { text: "Reframe"; font.weight: Font.DemiBold; font.pixelSize: Theme.fontSizeTitle; Accessible.ignored: true }

        // the project name: an editable affordance, quiet until hovered
        Interactive {
            id: nameButton
            name: "Rename project"
            tip: "Rename project"
            Layout.fillWidth: true
            Layout.minimumWidth: Theme.space6
            implicitHeight: Theme.controlHeight
            onActivated: {
                renameField.text = root.projectName
                renameDialog.open()
            }
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusSmall
                color: nameButton.stateLayer
            }
            Row {
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.leftMargin: Theme.space2
                spacing: Theme.space1
                width: parent.width - Theme.space4
                Txt {
                    text: root.projectName
                    elide: Text.ElideMiddle
                    width: parent.width - pencil.width - parent.spacing
                    anchors.verticalCenter: parent.verticalCenter
                }
                Icon {
                    id: pencil
                    name: "pencil"
                    size: Theme.iconSizeSmall
                    color: Theme.muted
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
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
                        current: root.tool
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

        // phone
        ColumnLayout {
            id: phoneColumn
            visible: Theme.phone
            anchors.fill: parent
            spacing: Theme.space2
            Item {
                id: phonePlayerHost
                Layout.fillWidth: true
                Layout.preferredHeight: phoneColumn.height * 0.46
            }
            Item {
                id: phoneTimelineHost
                Layout.fillWidth: true
                Layout.fillHeight: true
            }
            ToolRail {
                id: bottomRail
                horizontal: true
                model: root.tools
                current: root.tool
                name: "Tools"
                Layout.fillWidth: true
                Layout.preferredHeight: implicitHeight
                onPicked: id => { root.tool = id; root.toolPicked(id); root.openSheet() }
            }
        }
    }

    BottomSheet {
        id: panelSheet
        title: root.hasSelection ? "Details" : root.toolLabel(root.tool)
        heightFraction: 0.6
        SlotHost {
            slot: root.hasSelection ? root.detailsSlot : root.toolPanelSlot
            emptyTitle: root.toolLabel(root.tool)
            emptyHint: "Import media to begin"
        }
    }
    ShortcutSheet { id: shortcuts }
    PopupMenu {
        id: projectActions
        name: "More actions"
        model: [
            { label: "New project", icon: "folder-plus" },
            { label: "Open project", icon: "folder-open" },
            { label: "Save project", icon: "save" },
            { label: "Save project as", icon: "file-text", enabled: root.canSaveAs },
            { label: "Keyboard shortcuts", icon: "keyboard" }
        ]
        onTriggered: index => {
            if (index === 0) root.newRequested()
            else if (index === 1) root.openRequested()
            else if (index === 2) root.saveRequested()
            else if (index === 3) root.saveAsRequested()
            else shortcuts.open()
        }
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
    }
}
