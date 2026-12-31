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
    property string projectName: qsTr("Untitled")
    property var recentProjects: [] // the menu leaves out the one that is open
    readonly property var otherProjects: recentProjects.filter(function (item) { return item.path !== root.currentProjectFolder })
    signal recentsCleared(var paths)
    property string currentProjectFolder: ""
    // the canvas in words, under the name in the phone's top bar ("1080 × 1920 · 30 fps")
    property string canvasSummary: ""
    property bool unsaved: false // there are changes since the last save
    property bool canExport: false
    // the export in flight ({state, fraction}); the top bar shows its progress on every tool
    property var exportStatus: ({ state: "idle", fraction: 0 })
    signal exportCancelRequested
    property bool canUndo: false
    property bool canRedo: false
    property bool updatesSupported: false
    property var tracks: []
    property var captions: []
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
    property bool hasMedia: false // imported, though nothing is on the timeline yet
    property string tool: "media"
    // over the timeline while there is something to show in it
    property Component barsSlot: null
    // edits of a crashed session that wait to be recovered or discarded; nothing can be edited before
    property int waitingEdits: 0
    signal recoverRequested
    signal recoveryDiscardRequested
    // a still picture is open: the player is a canvas of this size, with `canvasBar` under it
    property bool still: false
    property size pictureSize: Qt.size(0, 0)
    property Component canvasBar: null
    property bool timelineHidden: false
    property bool stageTaken: false // taps on the picture are for what is on it
    property var tools: [
        { id: "media", icon: "folder", label: qsTr("Media") },
        { id: "audio", icon: "audio-lines", label: qsTr("Audio") },
        { id: "text", icon: "type", label: qsTr("Text") },
        { id: "library", icon: "package", label: qsTr("Library") },
        { id: "generate", icon: "brain", label: qsTr("Generate") },
        { id: "stickers", icon: "sticker", label: qsTr("Stickers") },
        { id: "draw", icon: "square-pen", label: qsTr("Draw") },
        { id: "templates", icon: "layout-list", label: qsTr("Templates") },
        { id: "charts", icon: "chart-spline", label: qsTr("Charts") },
        { id: "pages", icon: "panel-top", label: qsTr("HTML scenes") },
        { id: "effects", icon: "sparkles", label: qsTr("Effects") },
        { id: "transitions", icon: "split", label: qsTr("Transitions") },
        { id: "animations", icon: "wand-sparkles", label: qsTr("Animations") },
        { id: "filters", icon: "blend", label: qsTr("Filters") },
        { id: "mask", icon: "vector-square", label: qsTr("Mask") },
        { id: "chroma", icon: "droplet", label: qsTr("Chroma key") },
        { id: "canvas", icon: "ratio", label: qsTr("Canvas") },
        { id: "brand", icon: "brush", label: qsTr("Brand") },
        { id: "color", icon: "palette", label: qsTr("Colour") },
        { id: "adjust", icon: "sliders-horizontal", label: qsTr("Adjust") },
        { id: "captions", icon: "captions", label: qsTr("Captions") },
        { id: "teleprompter", icon: "monitor-play", label: qsTr("Prompter") },
        { id: "smart", icon: "sparkles", label: qsTr("Smart tools") },
        { id: "chat", icon: "bot", label: qsTr("Chat") }
    ]
    readonly property var toolGroups: [
        { id: "media", icon: "folder", label: qsTr("Media"), tools: ["media", "generate"] },
        { id: "audio", icon: "audio-lines", label: qsTr("Audio"), tools: ["audio"] },
        { id: "text", icon: "type", label: qsTr("Text"), tools: ["text"] },
        { id: "graphics", icon: "package", label: qsTr("Graphics"), tools: ["library", "stickers", "draw", "templates", "charts", "pages"] },
        { id: "effects-group", icon: "sparkles", label: qsTr("Effects"), tools: ["effects", "transitions", "animations", "filters", "mask", "chroma"] },
        { id: "colour-group", icon: "palette", label: qsTr("Colour"), tools: ["color", "adjust"] },
        { id: "captions", icon: "captions", label: qsTr("Captions"), tools: ["captions"] },
        { id: "canvas-group", icon: "ratio", label: qsTr("Canvas and brand"), tools: ["canvas", "brand"] },
        { id: "smart-group", icon: "wand-sparkles", label: qsTr("Smart tools"), tools: ["smart", "teleprompter"] }
    ]
    readonly property var railTools: toolGroups.map(function (group) {
        return { id: group.id, icon: group.icon, label: group.label }
    })
    property var _lastToolByGroup: ({})
    readonly property var activeToolGroup: {
        for (var i = 0; i < toolGroups.length; i++)
            if (toolGroups[i].tools.indexOf(tool) >= 0)
                return toolGroups[i]
        // a phone has some of a clip's properties in panels of their own
        if (tool === "speed" || tool === "volume")
            return { id: tool, icon: "", label: toolLabel(tool), tools: [tool] }
        return toolGroups[0]
    }
    readonly property var activeGroupTools: {
        var result = []
        for (var i = 0; i < activeToolGroup.tools.length; i++) {
            var id = activeToolGroup.tools[i]
            if (id !== "adjust" || !LayoutClass.desktop)
                result.push({ id: id, label: toolLabel(id) })
        }
        return result
    }
    readonly property int activeGroupIndex: {
        for (var i = 0; i < activeGroupTools.length; i++)
            if (activeGroupTools[i].id === tool)
                return i
        return 0
    }
    function chooseToolGroup(id) {
        for (var i = 0; i < toolGroups.length; i++) {
            var group = toolGroups[i]
            if (group.id !== id)
                continue
            var next = _lastToolByGroup[id]
            if (group.tools.indexOf(next) < 0 || (next === "adjust" && LayoutClass.desktop))
                next = group.tools[0]
            tool = next
            toolPicked(next)
            return
        }
    }
    function chooseGroupTool(index) {
        if (index < 0 || index >= activeGroupTools.length)
            return
        var id = activeGroupTools[index].id
        _lastToolByGroup[activeToolGroup.id] = id
        tool = id
        toolPicked(id)
    }
    onToolChanged: {
        for (var i = 0; i < toolGroups.length; i++)
            if (toolGroups[i].tools.indexOf(tool) >= 0) {
                _lastToolByGroup[toolGroups[i].id] = tool
                break
            }
    }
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
    // "edit" or "chat": two arrangements of the same player, timeline and selection
    property string workspace: "edit"
    readonly property bool chatting: workspace === "chat"
    property Component chatSlot: null
    // the clips the agent changed last
    property var markedClips: []
    signal workspacePicked(string id)
    signal agentSettingsRequested
    signal modelSettingsRequested
    // A still is open, and not the video.
    property bool designing: false
    signal checkRequested
    signal rangeActionRequested(string action, real from, real to)
    signal notesRequested
    signal languageRequested
    signal stillsRequested
    property Component mediaSlot: null
    property Component detailsSlot: null
    property Component stageSlot: null
    property alias timeline: timelineView
    property alias player: playerFrame
    property alias toasts: toastHost
    property alias toolPanel: dockedPanel
    readonly property bool hasSelection: timelineView.selection.length > 0
    property var _focusAtPointerPress: null
    // the clip picked last, which the inspector shows too (the phone's toolbar adapts to its kind), or null
    readonly property var selectedClip: {
        if (!hasSelection)
            return null
        var hit = TimelineMath.find(tracks, timelineView.selection[timelineView.selection.length - 1])
        return hit ? hit.clip : null
    }
    readonly property bool landscape: width > height
    readonly property real _safeBottom: SafeArea.margins.bottom
    readonly property string layoutClass: LayoutClass.name
    signal newRequested
    signal openRequested
    signal recentOpenedRequested(string path)
    signal saveRequested
    // every project is kept in the app's storage: there are no folders to open or save to
    property bool library: false
    readonly property var saveAsEntry: ({ id: "saveas", label: library ? qsTr("Save a copy") : qsTr("Save project as"), icon: "file-text" })
    readonly property var otherEditorEntry: ({ id: "timeline", label: qsTr("Export the cut for another editor"), icon: "upload" })
    readonly property var notesEntry: ({ id: "notes", label: qsTr("Notes on the picture"), icon: "pencil" })
    readonly property var stillsEntry: ({ id: "stills", label: qsTr("Thumbnails and pictures"), icon: "images" })
    readonly property var agentEntry: ({ id: "agent", label: qsTr("AI settings"), icon: "bot" })
    readonly property var checkEntry: ({ id: "check", label: root.designing ? qsTr("Check the design") : qsTr("Check the edit"), icon: "list-checks" })
    readonly property var modelsEntry: ({ id: "models", label: qsTr("On-device models"), icon: "download" })
    readonly property var languageEntry: ({ id: "language", label: qsTr("Language"), icon: "languages" })
    readonly property var licencesEntry: ({ id: "licences", label: qsTr("Licences"), icon: "file-text" })
    signal saveAsRequested
    signal exportRequested
    signal timelineExportRequested
    signal undoRequested
    signal redoRequested
    signal playToggled(bool playing)
    signal seekRequested(real ticks)
    signal stepFramesRequested(int frames)
    signal importRequested
    signal addMediaRequested // from the empty player, once there is media
    signal toolPicked(string id)
    signal captionTimesEdited(string id, var clip, real start, real end)
    signal captionRequested(string id, var clip, int lane, real start)
    signal renameRequested(string name)
    signal duplicateRequested
    signal backRequested
    signal updatesRequested
    signal licencesRequested
    // the timeline toolbar's and the clip menu's edits (ids of the session's actions)
    signal clipActionRequested(string action)
    signal markerActionRequested(string action, string marker)
    signal trackAddRequested(string kind)
    signal magnetToggled(bool on)
    signal previewScalePicked(real scale)
    signal closePanelsRequested
    property bool magnet: true
    property real previewScale: 0.5
    // The clip's menu: what applies to the kind of clip that is selected.
    function clipMenu() {
        var kind = selectedClip ? selectedClip.kind : ""
        var many = timelineView.selection.length > 1
        var media = kind === "video" || kind === "audio"
        var list = [
            { action: "split", label: qsTr("Split at playhead"), icon: "scissors" },
            { action: "duplicate", label: qsTr("Duplicate"), icon: "copy" },
            { action: "ask_agent", label: many ? qsTr("Ask the agent about these clips") : qsTr("Ask the agent about this clip"), icon: "bot" }
        ]
        if (kind === "video" && !many) {
            list.push({ action: "freeze", label: qsTr("Freeze the frame at the playhead"), icon: "pause" })
            list.push({ action: "extract_audio", label: qsTr("Extract audio"), icon: "audio-lines", enabled: selectedClip.has_audio === true })
        }
        if (media && !many)
            list.push({ action: "reverse", label: qsTr("Play backwards"), icon: "rewind", checked: selectedClip.reversed === true })
        if (kind === "graphic" && !many)
            list.push({ action: "save_vector", label: qsTr("Save as SVG"), icon: "download" })
        if (kind === "page" && !many)
            list.push({ action: "page_to_layers", label: qsTr("Turn into layers"), icon: "layers" },
                { action: "save_page", label: qsTr("Save as HTML"), icon: "download" })
        if ((kind === "text" || kind === "sticker") && !many)
            list.push({ action: "follow_motion", label: qsTr("Track the motion under it"), icon: "crosshair" })
        if (kind === "compound" && !many)
            list.push({ action: "ungroup", label: qsTr("Take the compound clip apart"), icon: "ungroup" })
        if (many) {
            list.push({ action: "link_clips", label: qsTr("Keep these clips in sync"), icon: "link" })
            list.push({ action: "make_group", label: qsTr("Move these clips together"), icon: "group" })
            // a compound clip takes the place of clips that lie on one track of pictures
            var on = timelineView.tracks.filter(function (track) {
                return track.clips.some(function (clip) { return timelineView.selection.indexOf(clip.id) >= 0 })
            })
            if (on.length === 1 && on[0].kind !== "audio")
                list.push({ action: "group", label: qsTr("Make a compound clip"), icon: "layers" })
        }
        if (selectedClip && selectedClip.out_of_sync !== undefined)
            list.push({ action: "sync_link", label: qsTr("Bring back in sync"), icon: "refresh-cw" })
        if (selectedClip && selectedClip.link !== undefined)
            list.push({ action: "unlink_clips", label: kind === "audio" ? qsTr("Unlink from the picture") : qsTr("Unlink from the sound"), icon: "unlink" })
        if (selectedClip && selectedClip.group !== undefined)
            list.push({ action: "release_group", label: qsTr("Take the group apart"), icon: "ungroup" })
        if (selectedClip && selectedClip.on_main === false)
            list.push({ action: "set_follow", label: qsTr("Keep its place on the main clip"), icon: "crosshair", checked: selectedClip.follow === true })
        return list.concat([
            { separator: true },
            { action: "delete", label: qsTr("Delete"), icon: "trash", danger: true },
            { action: "ripple_delete", label: qsTr("Delete and close the gap"), icon: "trash", danger: true }
        ])
    }
    function _clipMenuPicked(action) {
        if (action === "split") timelineView.splitAt(timelineView.playhead)
        else if (action === "duplicate") root.duplicateRequested()
        else if (action === "delete") timelineView.deleteRequested(timelineView.selection.slice())
        else root.clipActionRequested(action)
    }
    property alias fullscreen: playerFrame.fullscreen
    signal fullscreenToggled(bool on)

    // the actions and tools of the selected clip, by its kind (the phone's toolbar when a clip is
    // selected); the first entry steps back to the tools
    readonly property var clipTools: {
        var kind = selectedClip ? selectedClip.kind : "video"
        var audio = kind === "audio"
        var picture = kind !== "audio"
        var media = kind === "video" || kind === "audio" || kind === "image"
        var list = [{ id: "back", icon: "chevron-left", label: qsTr("Tools") },
                    { id: "split", icon: "scissors", label: qsTr("Split") },
                    { id: "delete", icon: "trash", label: qsTr("Delete") },
                    { id: "duplicate", icon: "copy", label: qsTr("Duplicate") }]
        if (!audio)
            list.push({ id: "adjust", icon: "sliders-horizontal", label: qsTr("Adjust") })
        if (media)
            list.push({ id: "speed", icon: "gauge", label: qsTr("Speed") })
        if (kind === "video" || audio)
            list.push({ id: "volume", icon: "volume-2", label: qsTr("Volume") })
        if (picture) {
            list.push({ id: "color", icon: "palette", label: qsTr("Colour") })
            list.push({ id: "filters", icon: "blend", label: qsTr("Filters") })
            list.push({ id: "effects", icon: "sparkles", label: qsTr("Effects") })
            list.push({ id: "transitions", icon: "split", label: qsTr("Transitions") })
            list.push({ id: "animations", icon: "wand-sparkles", label: qsTr("Animations") })
            list.push({ id: "mask", icon: "vector-square", label: qsTr("Mask") })
            list.push({ id: "chroma", icon: "droplet", label: qsTr("Chroma key") })
        }
        if (kind === "video" || kind === "image")
            list.push({ id: "crop", icon: "crop", label: qsTr("Crop") })
        list.push({ id: "more", icon: "ellipsis", label: qsTr("More") })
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
        } else if (id === "crop") {
            playerFrame.cropToggled(!playerFrame.cropping)
        } else if (id === "chat") {
            root.workspacePicked("chat")
        } else if (id === "more") {
            clipMenuPopup.openAt(null)
        } else {
            root.tool = id
            root.toolPicked(id)
            dockedPanel.open()
        }
    }
    function projectMenuPicked(id) {
        if (id === "recent") recentProjectsMenu.openAt(projectActionsButton)
        else if (String(id).startsWith("recent:")) root.recentOpenedRequested(String(id).slice(7))
        else if (id === "new") root.newRequested()
        else if (id === "open") root.openRequested()
        else if (id === "save") root.saveRequested()
        else if (id === "saveas") root.saveAsRequested()
        else if (id === "timeline") root.timelineExportRequested()
        else if (id === "licences") root.licencesRequested()
        else if (id === "agent") root.agentSettingsRequested()
        else if (id === "models") root.modelSettingsRequested()
        else if (id === "check") root.checkRequested()
        else if (id === "notes") root.notesRequested()
        else if (id === "language") root.languageRequested()
        else if (id === "stills") root.stillsRequested()
        else if (id === "snap") timelineView.snapping = !timelineView.snapping
        else if (id === "fit") timelineView.zoomToFit()
        else if (id === "magnet") root.magnetToggled(!root.magnet)
        else if (id === "linked") timelineView.linkedEditing = !timelineView.linkedEditing
        else if (id === "loop") playerFrame.loopToggled(!playerFrame.looping)
        else if (id === "fullscreen") root.fullscreenToggled(true)
        else if (id === "marker") timelineView.markerRequested(TimelineMath.quantize(timelineView.playhead, timelineView.frameTicks))
        else if (id === "overlay" || id === "audio") root.trackAddRequested(id)
        else if (String(id).startsWith("scale:")) root.previewScalePicked(Number(id.slice(6)))
        else if (id === "canvas" || id === "brand") {
            root.tool = id
            root.toolPicked(id)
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
        else if (id === "workspace") root.workspacePicked(root.chatting ? "edit" : "chat")
        else if (event.key === Qt.Key_Escape && playerFrame.fullscreen) root.fullscreenToggled(false)
        else if (event.key === Qt.Key_Back && playerFrame.fullscreen) root.fullscreenToggled(false)
        else if (event.key === Qt.Key_Back && dockedPanel.opened) dockedPanel.close()
        else if (event.key === Qt.Key_Back && Theme.phone) root.backRequested()
        else {
            var focused = root.Window.activeFocusItem
            if (focused && focused.cursorPosition !== undefined)
                return
            if (!timelineView.dispatchKey(event.key, event.modifiers))
                return
        }
        event.accepted = true
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.ground
    }

    TapHandler {  // a click outside a text field ends the typing in it
        onPressedChanged: if (pressed) root._focusAtPointerPress = root.Window.activeFocusItem
        onTapped: eventPoint => {
            var item = root._focusAtPointerPress
            root._focusAtPointerPress = null
            if (!item || item !== root.Window.activeFocusItem || item.cursorPosition === undefined)
                return
            var p = item.mapFromItem(root, eventPoint.position.x, eventPoint.position.y)
            if (p.x < 0 || p.y < 0 || p.x > item.width || p.y > item.height)
                root.forceActiveFocus()
        }
    }

    // Scrolls to the text field in use, when the keyboard has made its panel smaller.
    function revealFocus() {
        var item = phoneLayout.typing ? root.Window.activeFocusItem : null
        var view = item ? item.parent : null
        while (view && (view.contentY === undefined || view.contentItem === undefined))
            view = view.parent
        if (!view)
            return
        var top = item.mapToItem(view.contentItem, 0, 0).y
        if (top < view.contentY || top + item.height > view.contentY + view.height)
            view.contentY = Format.clamp(top - Theme.space4, 0, Math.max(0, view.contentHeight - view.height))
    }

    Connections {
        target: root.Window.window
        function onActiveFocusItemChanged() { Qt.callLater(root.revealFocus) }
    }

    readonly property Component toolPanelSlot: tool === "chat" ? (chatting ? null : chatSlot) : toolSlots[tool] !== undefined ? toolSlots[tool] : mediaSlot

    PlayerFrame {
        id: playerFrame
        parent: fullscreen ? fullHost : (Theme.phone ? phonePlayerHost : (root.chatting ? chatPlayerHost : deskPlayerHost))
        anchors.fill: parent
        onFullscreenChanged: forceActiveFocus()
        onFullscreenToggled: on => root.fullscreenToggled(on)
        aspect: root.aspect
        playing: root.playing
        position: root.playhead
        duration: root.duration
        fpsNum: root.fpsNum
        fpsDen: root.fpsDen
        stageEmpty: root.stageEmpty
        hasMedia: root.hasMedia
        keySequences: root.keySequences
        compact: Theme.phone && !fullscreen
        still: root.still
        pictureSize: root.pictureSize
        canvasBar: root.canvasBar
        tappable: !root.stageTaken
        onPlayToggled: p => root.playToggled(p)
        onSeekRequested: t => root.seekRequested(t)
        onStepRequested: n => root.stepFramesRequested(n)
        onImportRequested: root.importRequested()
        onAddRequested: root.addMediaRequested()
        // the frame and its handles live in the fitted canvas rectangle, not over the transport below it
        Loader {
            x: playerFrame.stageRect.x
            y: playerFrame.stageRect.y
            width: playerFrame.stageRect.width
            height: playerFrame.stageRect.height
            visible: !root.stageEmpty // an empty project renders a black frame over the way to start
            sourceComponent: root.stageSlot
        }
    }

    Rectangle {  // the player over the whole window
        id: fullHost
        anchors.fill: parent
        z: 10
        visible: playerFrame.fullscreen
        color: Theme.stage
        // nothing under it takes the pointer
        TapHandler { gesturePolicy: TapHandler.ReleaseWithinBounds }
    }

    // ---- the timeline with its toolbar ------------------------------------------------------------
    Item {
        id: timelineBox
        parent: Theme.phone ? phoneTimelineHost : (root.chatting ? chatTimelineHost : deskTimelineHost)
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
            NoticeBar {
                id: recoveryBar
                visible: root.waitingEdits > 0
                Layout.fillWidth: true
                Layout.margins: Theme.space1
                text: root.waitingEdits === 1 ? qsTr("1 edit from a session that closed unexpectedly is waiting")
                                              : qsTr("%n edits from a session that closed unexpectedly are waiting", "", root.waitingEdits)
                Btn { text: qsTr("Recover"); name: qsTr("Recover the edits"); onActivated: root.recoverRequested() }
                Btn { text: qsTr("Discard"); name: qsTr("Discard the edits"); variant: "ghost"; onActivated: root.recoveryDiscardRequested() }
            }
            RowLayout {
                id: timelineTools
                visible: !Theme.phone
                Layout.fillWidth: true
                spacing: Theme.space1
                // Six 44 px controls plus a divider fit within the phone timeline action row.
                readonly property int toolSize: Theme.phone ? Theme.hitMinTouch : Theme.controlHeight
                IconBtn { size: timelineTools.toolSize; icon: "undo-2"; name: qsTr("Undo"); enabled: root.canUndo; onActivated: root.undoRequested() }
                IconBtn { size: timelineTools.toolSize; icon: "redo-2"; name: qsTr("Redo"); enabled: root.canRedo; onActivated: root.redoRequested() }
                Rectangle { Layout.alignment: Qt.AlignVCenter; width: Theme.borderWidth; height: Theme.iconSize; color: Theme.border }
                IconBtn { size: timelineTools.toolSize; icon: "scissors"; name: qsTr("Split at playhead"); enabled: timelineView.canSplitAt(timelineView.playhead); onActivated: timelineView.splitAt(timelineView.playhead) }
                IconBtn {
                    size: timelineTools.toolSize
                    icon: "trash"
                    name: qsTr("Delete selection")
                    enabled: root.hasSelection
                    onActivated: timelineView.deleteRequested(timelineView.selection.slice())
                }
                IconBtn { size: timelineTools.toolSize; icon: "copy"; name: qsTr("Duplicate selection"); enabled: root.hasSelection
                          onActivated: root.duplicateRequested() }
                IconBtn {
                    id: moreClipActions
                    size: timelineTools.toolSize
                    icon: "ellipsis"
                    name: qsTr("More clip actions")
                    enabled: root.hasSelection
                    onActivated: clipMenuPopup.openAt(moreClipActions)
                }
                Rectangle { Layout.alignment: Qt.AlignVCenter; width: Theme.borderWidth; height: Theme.iconSize; color: Theme.border }
                IconBtn { size: timelineTools.toolSize; icon: "bookmark"; name: qsTr("Add a marker at the playhead")
                          onActivated: timelineView.markerRequested(TimelineMath.quantize(timelineView.playhead, timelineView.frameTicks)) }
                IconBtn {
                    id: addTrackButton
                    size: timelineTools.toolSize
                    icon: "list-plus"
                    name: qsTr("Add a track")
                    onActivated: addTrackMenu.openAt(addTrackButton)
                }
                IconBtn { size: timelineTools.toolSize; icon: "magnet"; name: qsTr("Snapping"); checkable: true; follows: timelineView.snapping
                          onToggled: v => timelineView.snapping = v }
                IconBtn { size: timelineTools.toolSize; icon: "chevrons-left"; name: qsTr("Keep the main track packed"); checkable: true; follows: root.magnet
                          onToggled: v => root.magnetToggled(v) }
                IconBtn { size: timelineTools.toolSize; icon: "link"; name: qsTr("Edit linked clips together"); checkable: true; follows: timelineView.linkedEditing
                          onToggled: v => timelineView.linkedEditing = v }
                Item { Layout.fillWidth: true }
                IconBtn { icon: "minus"; name: qsTr("Zoom out"); visible: !Theme.phone; onActivated: timelineView.zoomBy(0.8) }
                IconBtn { icon: "plus"; name: qsTr("Zoom in"); visible: !Theme.phone; onActivated: timelineView.zoomBy(1.25) }
                IconBtn { size: timelineTools.toolSize; icon: "scan-line"; name: qsTr("Fit timeline"); onActivated: timelineView.zoomToFit() }
            }
            ScrollArea {
                id: bars
                visible: root.barsSlot !== null && barsLoader.implicitHeight > 0
                name: qsTr("Animations of the graphic")
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(barsLoader.implicitHeight, 3.5 * (Theme.touch ? Theme.hitMinTouch : Theme.controlHeight))
                Loader {
                    id: barsLoader
                    width: bars.width
                    sourceComponent: root.barsSlot
                }
            }
            TimelineView {
                id: timelineView
                Layout.fillWidth: true
                Layout.fillHeight: true
                tracks: root.tracks
                captions: root.captions
                markers: root.markers
                playhead: root.playhead
                duration: root.duration
                fpsNum: root.fpsNum
                fpsDen: root.fpsDen
                pixelsPerSecond: root.pixelsPerSecond
                snapping: root.snapping
                selection: root.selection
                marked: root.markedClips
                keySequences: root.keySequences
                onClipMenuRequested: (clip, x, y) => clipMenuPopup.popupAt(x, y)
                onCaptionTimesEdited: (id, clip, start, end) => root.captionTimesEdited(id, clip, start, end)
                onCaptionOpened: (id, clip, lane, start) => {
                    if (Theme.phone)
                        root.pickPhoneTool("captions")
                    else {
                        root.tool = "captions"
                        root.toolPicked("captions")
                    }
                    root.captionRequested(id, clip, lane, start)
                }
                onMarkerMenuRequested: (id, x, y) => {
                    markerMenu.marker = id
                    markerMenu.popupAt(x, y)
                }
                onRangeMenuRequested: (from, to, x, y) => {
                    rangeMenu.from = from
                    rangeMenu.to = to
                    rangeMenu.popupAt(x, y)
                }
            }
        }
    }

    // ---- top bar ----------------------------------------------------------------------------------
    // On desktop systems it is the window's title bar too, and leaves room for the window's buttons.
    WindowDragArea {
        visible: topBar.visible && WindowChrome.shown && WindowChrome.dialogs === 0 // WindowFrame has one over dialogs
        width: parent.width
        height: body.y
        controls: topBar
    }
    RowLayout {
        id: topBar
        visible: !Theme.phone
        x: Theme.space2 + WindowChrome.leftInset
        y: (body.y - height) / 2
        width: parent.width - x - Theme.space2 - WindowChrome.rightInset
        height: Theme.controlHeight
        spacing: Theme.space2
        BrandMark { size: Theme.iconSize + Theme.space1 }
        Txt { text: "reframe"; font.weight: Font.DemiBold; font.pixelSize: Theme.fontSizeTitle; Accessible.ignored: true }

        Item { Layout.fillWidth: true }
        // The project name is an editable, quiet ghost button.
        Btn {
            id: nameButton
            text: root.projectName
            icon: "pencil"
            name: qsTr("Rename project")
            tip: root.unsaved ? qsTr("Rename project. It has changes that are not saved") : qsTr("Rename project")
            variant: "ghost"
            Badge {
                objectName: "unsavedMark"
                visible: root.unsaved
                tone: "accent"
                x: Math.min((nameButton.width + nameButton.implicitWidth) / 2 - Theme.pad + Theme.space2, nameButton.width - width)
                anchors.verticalCenter: parent.verticalCenter
                Accessible.ignored: true // the button says it
            }
            Layout.fillWidth: true
            Layout.minimumWidth: Theme.space6
            Layout.maximumWidth: implicitWidth
            onActivated: root.openRename()
        }
        Item { Layout.fillWidth: true }
        Segmented {
            name: qsTr("Workspace")
            model: [{ value: "chat", label: qsTr("Chat") }, { value: "edit", label: qsTr("Edit") }]
            selection: root.chatting ? 0 : 1
            onPicked: (index, value) => root.workspacePicked(value)
        }
        Progress {
            visible: root.exportStatus.state === "running"
            Layout.preferredWidth: roomForLabel
            value: root.exportStatus.fraction
            label: qsTr("Exporting")
            cancelName: qsTr("Stop the export")
            cancellable: true
            onCanceled: root.exportCancelRequested()
        }

        IconBtn {
            id: projectActionsButton
            icon: "menu"
            name: qsTr("More actions")
            onActivated: projectActions.openAt(projectActionsButton)
        }
        Btn {
            text: qsTr("Export")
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
        y: Math.max(Theme.titleBarHeight, WindowChrome.height)
        width: parent.width - 2 * Theme.space2
        height: parent.height - y - Theme.space2

        // the chat beside the player over the timeline
        SplitPane {
            id: chatLayout
            visible: !Theme.phone && root.chatting
            anchors.fill: parent
            orientation: Qt.Horizontal
            storeKey: "shell.chat." + LayoutClass.name
            name: qsTr("Chat divider")
            Item {
                SplitView.preferredWidth: chatLayout.stored(0, 400)
                SplitView.minimumWidth: 300
                Panel {
                    anchors.fill: parent
                    title: qsTr("Chat")
                    SlotHost {
                        slot: !Theme.phone && root.chatting ? root.chatSlot : null
                        emptyIcon: "bot"
                    }
                }
            }
            ColumnLayout {
                SplitView.fillWidth: true
                SplitView.minimumWidth: 300
                spacing: Theme.space2
                Panel {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    title: root.still ? qsTr("Canvas") : qsTr("Player")
                    Item {
                        id: chatPlayerHost
                        anchors.fill: parent
                        anchors.margins: Theme.space2
                    }
                }
                Item {
                    id: chatTimelineHost
                    visible: !root.timelineHidden
                    Layout.fillWidth: true
                    Layout.preferredHeight: Theme.trackHeight * 2 + Theme.rulerHeight + Theme.controlHeight + Theme.space5
                }
            }
        }

        // desktop and tablet
        SplitPane {
            id: vertical
            visible: !Theme.phone && !root.chatting
            anchors.fill: parent
            orientation: Qt.Vertical
            storeKey: "shell.vertical"
            name: qsTr("Timeline divider")
            SplitPane {
                id: top
                SplitView.fillHeight: true
                SplitView.minimumHeight: 340
                orientation: Qt.Horizontal
                storeKey: "shell.top." + LayoutClass.name
                name: qsTr("Panel divider")
                RowLayout {
                    SplitView.preferredWidth: top.stored(0, Theme.phone ? 0 : 360)
                    SplitView.minimumWidth: 220
                    spacing: Theme.space2
                    ToolRail {
                        id: rail
                        model: root.railTools
                        selection: root.activeToolGroup.id
                        Layout.fillHeight: true
                        onPicked: id => root.chooseToolGroup(id)
                    }
                    Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        TabStrip {
                            id: tabs
                            visible: LayoutClass.tablet
                            width: parent.width
                            model: [{ label: root.toolLabel(root.tool) }, { label: qsTr("Details") }]
                            name: qsTr("Panel tabs")
                        }
                        Item {
                            anchors.fill: parent
                            anchors.topMargin: tabs.visible ? tabs.height + Theme.space1 : 0
                            Panel {
                                anchors.fill: parent
                                visible: !LayoutClass.tablet || tabs.current === 0
                                title: root.toolLabel(root.tool)
                                TabStrip {
                                    id: groupTabs
                                    visible: root.activeGroupTools.length > 1
                                    anchors.left: parent.left
                                    anchors.right: parent.right
                                    anchors.leftMargin: Theme.pad
                                    anchors.rightMargin: Theme.pad
                                    anchors.top: parent.top
                                    anchors.topMargin: Theme.space1
                                    model: root.activeGroupTools
                                    selection: root.activeGroupIndex
                                    name: qsTr("%1 tools").arg(root.activeToolGroup.label)
                                    onPicked: index => root.chooseGroupTool(index)
                                }
                                SlotHost {
                                    anchors.topMargin: groupTabs.visible ? groupTabs.height + Theme.space1 + Theme.space3 : 0
                                    slot: root.toolPanelSlot
                                    emptyTitle: root.toolLabel(root.tool)
                                    emptyHint: qsTr("Import media to begin")
                                }
                            }
                            Panel {
                                anchors.fill: parent
                                visible: LayoutClass.tablet && tabs.current === 1
                                title: qsTr("Details")
                                SlotHost {
                                    slot: root.detailsSlot
                                    emptyIcon: "sliders-horizontal"
                                    emptyTitle: root.hasSelection ? qsTr("Details") : qsTr("Nothing selected")
                                    emptyHint: root.hasSelection ? "" : qsTr("Select a clip to edit it")
                                }
                            }
                        }
                    }
                }
                Item {
                    SplitView.fillWidth: true
                    SplitView.minimumWidth: 320 // the time and the buttons to play, with room around
                    Panel {
                        anchors.fill: parent
                        title: root.height <= 640 ? "" : root.still ? qsTr("Canvas") : qsTr("Player")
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
                        title: qsTr("Details")
                        SlotHost {
                            slot: root.detailsSlot
                            emptyIcon: "sliders-horizontal"
                            emptyTitle: root.hasSelection ? qsTr("Details") : qsTr("Nothing selected")
                            emptyHint: root.hasSelection ? "" : qsTr("Select a clip to edit it")
                        }
                    }
                }
            }
            Item {
                id: deskTimelineHost
                visible: !root.timelineHidden
                SplitView.preferredHeight: vertical.stored(1, timelineBox.implicitHeight)
                SplitView.minimumHeight: Math.min(timelineBox.implicitHeight * 0.6,
                        timelineTools.height + Theme.rulerHeight
                        + Math.max(1, root.tracks.length) * timelineView.trackPitch + Theme.space2)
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
        // The keyboard pushes the chat or the panel up; the player gives way but stays. Without that the
        // system moves the whole window, and what a finger was on with it.
        readonly property real keyboard: LayoutClass.keyboardHeight
        readonly property bool typing: keyboard > 0 && dockedPanel.opened && !root.chatting
        anchors.bottomMargin: keyboard
        onTypingChanged: Qt.callLater(root.revealFocus)
        columns: root.landscape ? 2 : 1
        rowSpacing: 0
        columnSpacing: 0

        PhoneTopBar {
            visible: !(phoneLayout.typing && root.landscape)
            Layout.fillWidth: true
            Layout.columnSpan: root.landscape ? 2 : 1
            projectName: root.projectName
            summary: root.canvasSummary
            canExport: root.canExport
            chatting: root.chatting
            onChatToggled: on => root.workspacePicked(on ? "chat" : "edit")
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
                visible: !phoneLayout.typing && !root.still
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
            Layout.preferredHeight: root.landscape ? -1 : root.chatting ? Math.round(phoneLayout.height * 0.55) : (phoneTimelineHost.visible ? phoneTimelineHost.preferredHeight : 0) + bottomArea.Layout.preferredHeight
            spacing: 0
            Rectangle {
                visible: root.chatting
                Layout.fillWidth: true
                Layout.fillHeight: true
                color: Theme.panel
                SlotHost {
                    anchors.topMargin: Theme.space1
                    anchors.bottomMargin: Theme.space2 + (phoneLayout.keyboard > 0 ? 0 : root._safeBottom)
                    slot: Theme.phone && root.chatting ? root.chatSlot : null
                    emptyIcon: "bot"
                }
            }
            Item {
                id: phoneTimelineHost
                visible: !root.chatting && !phoneLayout.typing && !root.timelineHidden
                // rows of tracks shown: a panel below leaves two, the toolbar up to four
                readonly property int rows: dockedPanel.opened ? (root.height >= 760 ? 2 : 1) : Math.max(2, Math.min(4, root.tracks.length))
                readonly property real wanted: Theme.rulerHeight + rows * timelineView.trackPitch + Theme.trackGap
                        + (dockedPanel.opened ? 0 : timelineView.trackOffset)
                        + (recoveryBar.visible ? recoveryBar.implicitHeight + 2 * Theme.space1 : 0)
                property real preferredHeight: wanted
                Behavior on preferredHeight { NumberAnimation { duration: Theme.durationMed; easing.type: Theme.easing } }
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: Theme.rulerHeight + timelineView.trackPitch
            }
            Item {
                id: bottomArea
                visible: !root.chatting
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
                    // a picture is no clip that is split or made faster
                    readonly property bool forClip: root.hasSelection && !root.still
                    model: forClip ? root.clipTools : root.railTools
                    current: forClip ? "" : root.activeToolGroup.id
                    name: qsTr("Tools")
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.topMargin: Theme.borderWidth
                    height: implicitHeight
                    onPicked: id => {
                        if (forClip)
                            root.pickPhoneTool(id)
                        else {
                            root.chooseToolGroup(id)
                            dockedPanel.open()
                        }
                    }
                }
                DockedPanel {
                    id: dockedPanel
                    onHeightChanged: Qt.callLater(root.revealFocus)
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    panelHeight: phoneLayout.typing ? Math.round(phoneLayout.height * (root.landscape ? 1 : 0.6)) : root.landscape ? Math.round(root.height * 0.6) : Math.max(Theme.rowTall * 4, Math.min(Theme.rowTall * 6, Math.round(root.height * 0.4)))
                    title: root.toolLabel(root.tool)
                    TabStrip {
                        id: phoneGroupTabs
                        visible: root.activeGroupTools.length > 1
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.leftMargin: Theme.pad
                        endSpace: Theme.space4
                        anchors.top: parent.top
                        model: root.activeGroupTools
                        selection: root.activeGroupIndex
                        name: qsTr("%1 tools").arg(root.activeToolGroup.label)
                        onPicked: index => root.chooseGroupTool(index)
                    }
                    SlotHost {
                        anchors.rightMargin: Theme.space4
                        anchors.topMargin: phoneGroupTabs.visible ? phoneGroupTabs.height + Theme.space2 : 0
                        slot: root.toolPanelSlot
                        emptyTitle: root.toolLabel(root.tool)
                        emptyHint: qsTr("Import media to begin")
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
    PopupMenu {
        id: clipMenuPopup
        name: qsTr("Clip")
        model: root.hasSelection ? root.clipMenu() : []
        onTriggered: (index, entry) => root._clipMenuPicked(entry.action)
    }
    PopupMenu {
        id: markerMenu
        property string marker: ""
        readonly property var shown: root.markers.find(function (m) { return m.id === marker })
        name: qsTr("Marker")
        model: [{ action: "follow", label: qsTr("Keep its place on the main clip"), icon: "crosshair", checked: !!shown && shown.follow === true },
                { action: "move", label: qsTr("Move to the playhead"), icon: "arrow-left-right" },
                { action: "remove", label: qsTr("Remove marker"), icon: "trash", danger: true }]
        onTriggered: (index, entry) => root.markerActionRequested(entry.action, marker)
    }
    PopupMenu {
        id: rangeMenu
        property real from: 0
        property real to: 0
        name: qsTr("This part of the timeline")
        model: [{ action: "ask", label: qsTr("Ask the agent about this part"), icon: "bot" },
                { action: "note", label: qsTr("Write a note about this part"), icon: "pencil" }]
        onTriggered: (index, entry) => root.rangeActionRequested(entry.action, from, to)
    }
    PopupMenu {
        id: addTrackMenu
        name: qsTr("Add a track")
        model: [{ kind: "overlay", label: qsTr("Picture and text track"), icon: "layers" },
                { kind: "audio", label: qsTr("Sound track"), icon: "audio-lines" }]
        onTriggered: (index, entry) => root.trackAddRequested(entry.kind)
    }
    readonly property var previewEntries: [{ scale: 1, label: qsTr("Full") }, { scale: 0.5, label: qsTr("Half") }, { scale: 0.25, label: qsTr("Quarter") }]
            .map(function (s) { return { id: "scale:" + s.scale, label: qsTr("Preview quality: %1").arg(s.label), icon: "monitor",
                                         checked: root.previewScale === s.scale ? true : undefined } })
    readonly property var updatesEntry: ({ id: "updates", label: qsTr("Check for updates"), icon: "download" })
    PopupMenu {
        id: projectActions
        name: Theme.phone ? qsTr("Project") : qsTr("More actions")
        model: Theme.phone ? [
            { id: "canvas", label: qsTr("Canvas"), icon: "ratio" },
            { id: "brand", label: qsTr("Brand"), icon: "brush" },
            { id: "save", label: qsTr("Save project"), icon: "save" },
            saveAsEntry,
            checkEntry,
            notesEntry,
            stillsEntry,
            { separator: true },
            { id: "fullscreen", label: qsTr("Full-screen preview"), icon: "maximize" },
            { id: "loop", label: qsTr("Loop playback"), icon: "repeat", checked: playerFrame.looping },
            { id: "marker", label: qsTr("Add a marker at the playhead"), icon: "bookmark" },
            { id: "overlay", label: qsTr("Add a picture and text track"), icon: "layers" },
            { id: "audio", label: qsTr("Add a sound track"), icon: "audio-lines" },
            { id: "snap", label: qsTr("Snapping"), icon: "magnet", checked: timelineView.snapping },
            { id: "magnet", label: qsTr("Keep the main track packed"), icon: "chevrons-left", checked: root.magnet },
            { id: "linked", label: qsTr("Edit linked clips together"), icon: "link", checked: timelineView.linkedEditing },
            { id: "fit", label: qsTr("Fit timeline to screen"), icon: "scan-line" }
        ].concat(previewEntries, [{ separator: true }, { id: "new", label: qsTr("New project"), icon: "folder-plus" }],
                 [agentEntry, modelsEntry, languageEntry, licencesEntry].concat(root.updatesSupported ? [updatesEntry] : [])) : [
            { id: "new", label: qsTr("New project"), icon: "folder-plus" }
        ].concat(root.otherProjects.length > 0 ? [{ id: "recent", label: qsTr("Open recent"), icon: "folder-open" }] : [],
                 root.library ? [] : [{ id: "open", label: qsTr("Open project"), icon: "folder-open" }], [
            { id: "save", label: qsTr("Save project"), icon: "save" },
            saveAsEntry,
            checkEntry,
            notesEntry,
            stillsEntry
        ], root.library ? [] : [otherEditorEntry], [
            { separator: true }
        ], previewEntries, [{ separator: true }, { id: "shortcuts", label: qsTr("Keyboard shortcuts"), icon: "keyboard" }],
                 [agentEntry, modelsEntry, languageEntry, licencesEntry].concat(root.updatesSupported ? [updatesEntry] : []))
        onTriggered: (index, entry) => root.projectMenuPicked(entry.id)
    }
    PopupMenu {
        id: recentProjectsMenu
        name: qsTr("Open recent")
        model: root.otherProjects.map(function (item) { return { id: "recent:" + item.path, label: item.name, icon: "folder-open", enabled: item.exists } })
            .concat([{ separator: true }, { id: "forget", label: qsTr("Clear this list"), icon: "x" }])
        onTriggered: (index, entry) => entry.id === "forget" ? root.recentsCleared(root.otherProjects.map(function (item) { return item.path }))
                                                             : root.projectMenuPicked(entry.id)
    }
    Modal {
        id: renameDialog
        title: qsTr("Rename project")
        acceptText: qsTr("Rename")
        onAboutToShow: renameField.forceActiveFocus()
        onAccepted: if (renameField.text !== "") root.renameRequested(renameField.text)
        Field {
            id: renameField
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            name: qsTr("Project name")
            text: root.projectName
        }
    }
    // Messages are shown over the start page too.
    property Item toastParent: root
    ToastHost {
        id: toastHost
        parent: root.toastParent
        anchors.fill: parent
        bottomInset: Theme.phone ? Theme.toolbarHeight + root._safeBottom : 0
    }
}
