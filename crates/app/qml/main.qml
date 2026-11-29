import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import QtCore
import org.reframe.app

ApplicationWindow {
    id: win
    visible: true
    width: 1440
    height: 900
    minimumWidth: 360
    minimumHeight: 480
    color: Theme.ground
    title: project.name + " - Reframe"

    Editor { id: backend }
    readonly property var project: JSON.parse(backend.project)
    readonly property var timelineData: JSON.parse(backend.timeline)
    readonly property var inspectorData: JSON.parse(backend.inspector)
    readonly property var assetData: JSON.parse(backend.assets)
    readonly property var historyData: JSON.parse(backend.history)
    readonly property var registriesData: JSON.parse(backend.registries)
    readonly property var exportData: JSON.parse(backend.exportStatus)
    readonly property var recentData: JSON.parse(backend.recent)
    property string captionFormat: "srt"
    property string mediaSelection: ""

    function act(action, args) {
        return JSON.parse(backend.invoke(action, JSON.stringify(args || ({}))))
    }
    function addMediaAtDrop(x, y) {
        var point = shell.timeline.mapFromItem(null, x, y)
        if (point.x >= 0 && point.y >= 0
                && point.x <= shell.timeline.width && point.y <= shell.timeline.height
                && mediaSelection !== "")
            act("add_to_timeline", { asset: mediaSelection })
    }
    function displayTimeline() {
        return {
            tracks: timelineData.tracks.map(function (track) {
                return Object.assign({}, track, {
                    id: String(track.id),
                    clips: track.clips.map(function (clip) {
                        return Object.assign({}, clip, { id: String(clip.id), label: clip.name })
                    })
                })
            }),
            markers: timelineData.markers.map(function (marker) {
                return Object.assign({}, marker, { id: String(marker.id), at: marker.time })
            })
        }
    }
    function allClips() {
        var clips = []
        for (var i = 0; i < timelineData.tracks.length; i++)
            clips = clips.concat(timelineData.tracks[i].clips)
        return clips
    }

    property var e2eDriver: null
    property int e2eStage: 0
    property int e2eWait: 0
    // the window width the session runs at (--e2e-width; the desktop default) and the layout
    // class that width has, so a layout check can restore it
    property int e2eWidth: 1280
    property string e2eClass: ""
    function e2eArg(name) {
        var prefix = "--e2e-" + name + "="
        for (var i = 0; i < Qt.application.arguments.length; i++)
            if (Qt.application.arguments[i].startsWith(prefix))
                return Qt.application.arguments[i].slice(prefix.length)
        return ""
    }
    function e2eAction(action, args) {
        var result = act(action, args)
        if (!result.ok)
            e2eFail(action + ": " + result.error)
        return result
    }
    function e2eFail(message) {
        e2eStage = -1
        if (e2eDriver)
            e2eDriver.report("FAIL editor e2e: " + message)
        e2eTimer.stop()
        Qt.exit(1)
    }
    function e2eDrag(item, target) {
        var from = item.mapToItem(null, item.width / 2, item.height / 2)
        e2eDriver.mouse(2, from.x, from.y, 0, 0)
        e2eDriver.mouse(0, from.x, from.y, 1, 0)
        for (var step = 1; step <= 8; step++)
            e2eDriver.mouse(2, from.x + (target.x - from.x) * step / 8,
                            from.y + (target.y - from.y) * step / 8, 1, 0)
        e2eDriver.mouse(1, target.x, target.y, 1, 0)
        e2eDriver.settle()
    }
    // The media grid of whichever arrangement is on screen: the panel component is instantiated
    // once per arrangement host, so a stored id would name a hidden copy in the other class.
    function e2eVisibleGrid() {
        var found = null
        function walk(it) {
            if (found || !it.visible)
                return
            if (it.objectName === "media-grid") {
                found = it
                return
            }
            for (var i = 0; i < it.children.length; i++)
                walk(it.children[i])
        }
        var rootItem = Theme.phone && shell.sheet.opened ? shell.sheet.contentItem : contentItem
        walk(rootItem)
        return found
    }
    function e2eKey(key, modifiers, text) {
        e2eDriver.key(0, key, modifiers, text)
        e2eDriver.key(1, key, modifiers, text)
        e2eDriver.settle()
    }
    function e2eLayoutCheck(expectedClip) {
        var selection = [String(expectedClip)]
        win.width = 480
        e2eDriver.wait(50)
        e2eDriver.report("E2E phone layout active")
        if (LayoutClass.name !== "phone")
            return e2eFail("phone layout did not activate at " + win.width + " px: " + LayoutClass.name)
        var controls = JSON.parse(e2eDriver.a11yScan())
        e2eDriver.report("E2E accessibility scan complete: " + controls.length)
        for (var i = 0; i < controls.length; i++) {
            if (controls[i].name === "")
                return e2eFail("unnamed phone control: " + controls[i].class)
            if (controls[i].enabled && (controls[i].width < 44 || controls[i].height < 44))
                return e2eFail("undersized phone control: " + controls[i].name)
        }
        win.width = 1280
        e2eDriver.wait(50)
        if (LayoutClass.name !== "desktop")
            return e2eFail("desktop layout did not activate at " + win.width + " px: " + LayoutClass.name)
        win.width = e2eWidth
        e2eDriver.wait(50)
        if (LayoutClass.name !== e2eClass)
            return e2eFail("the " + e2eClass + " layout did not come back at " + win.width + " px: "
                           + LayoutClass.name)
        var actual = timelineData.selection.clips.map(function (id) { return String(id) })
        if (actual.length !== selection.length || actual[0] !== selection[0])
            return e2eFail("selection did not survive layout changes")
    }
    function startE2e() {
        if (Qt.application.arguments.indexOf("--selftest-e2e") < 0)
            return
        e2eDriver = Qt.createQmlObject("import org.reframe.app; UiDriver {}", win, "e2e-driver")
        e2eDriver.captureLog()
        var folder = e2eArg("project")
        var media = e2eArg("media")
        if (folder === "" || media === "" || e2eArg("output") === "")
            return e2eFail("missing --e2e-project, --e2e-media or --e2e-output")
        var width = Number(e2eArg("width"))
        if (width > 0) {
            e2eWidth = width
            win.width = width
            e2eDriver.settle()
        }
        e2eClass = LayoutClass.name
        e2eAction("new_project", { name: "UI editing test", width: 96, height: 64 })
        e2eDriver.report("E2E project created")
        e2eAction("save_project_as", { folder: folder })
        e2eDriver.report("E2E project saved")
        e2eAction("import_media", { paths: [media] })
        e2eDriver.report("E2E import requested")
        e2eStage = 1
        e2eTimer.start()
    }

    // TEMPORARY local visual-audit harness (--audit-shots=DIR --audit-media=FILE); removed before commit.
    function startAudit() {
        auditDir = e2eArg("audit-shots")
        e2eDriver = Qt.createQmlObject("import org.reframe.app; UiDriver {}", win, "audit-driver")
        e2eDriver.captureLog()
        e2eAction("new_project", { width: 96, height: 64 })
        e2eAction("save_project_as", { folder: "/tmp/audit/project.reframe" })
        e2eStage = 100
        e2eTimer.start()
    }
    property string auditDir: ""
    function grabNow(path) {
        return shell.grabToImage(function (r) { r.saveToFile(path) })
    }
    function auditShot(name, desktopOnly) {
        var sizes = desktopOnly ? [[1280, 800, false]] : [[393, 852, true], [834, 1112, true], [1280, 800, false], [1440, 900, false]]
        for (var i = 0; i < sizes.length; i++) {
            LayoutClass.touchPrimary = sizes[i][2]
            win.width = sizes[i][0]
            win.height = sizes[i][1]
            LayoutClass.windowWidth = win.width
            e2eDriver.wait(150)
            e2eDriver.report("AUDIT shot " + name + " " + LayoutClass.name + " " + win.width + "x" + win.height)
            grabNow(auditDir + "/" + LayoutClass.name + "-" + win.width + "x" + win.height + "-" + name + ".png")
            e2eDriver.wait(120)
        }
    }
    function advanceAuditStep() {
        if (++e2eWait > 2400)
            return e2eFail("audit timed out at stage " + e2eStage)
        if (e2eStage === 100) {
            auditShot("empty")
            e2eAction("import_media", { paths: [e2eArg("audit-media")] })
            e2eStage = 101
            e2eWait = 0
        } else if (e2eStage === 101 && assetData.assets.length > 0) {
            auditShot("media")
            e2eAction("add_to_timeline", { asset: String(assetData.assets[0].id) })
            e2eStage = 102
            e2eWait = 0
        } else if (e2eStage === 102 && project.clip_count > 0) {
            auditShot("clips")
            e2eAction("add_text", { text: "Audit title" })
            var first = allClips()[0]
            e2eAction("select", { clips: [String(first.id)] })
            e2eStage = 103
            e2eWait = 0
        } else if (e2eStage === 103) {
            auditShot("selected")
            e2eAction("start_export", { output: "/tmp/audit/export.mp4" })
            e2eStage = 104
            e2eWait = 0
        } else if (e2eStage === 104) {
            auditShot("export", true)
            e2eAction("save_project", {})
            var log = e2eDriver.log()
            if (log !== "")
                e2eDriver.report("AUDIT Qt warnings:\n" + log)
            e2eDriver.report("AUDIT DONE")
            Qt.callLater(Qt.quit)
        }
    }
    // settle() pumps the event loop, so the 50 ms timer can re-enter here mid-gesture; nested
    // calls would re-run the same stage's drag and recurse until the JS stack overflows, so one
    // step runs at a time.
    property bool e2eAdvancing: false
    function advanceE2e() {
        if (e2eAdvancing)
            return
        e2eAdvancing = true
        try { advanceE2eStep() } finally { e2eAdvancing = false }
    }
    function advanceE2eStep() {
        if (++e2eWait > 1200)
            return e2eFail("timed out at stage " + e2eStage)
        if (e2eStage >= 100) {
            advanceAuditStep()
            return
        }
        if (e2eStage === 1 && assetData.assets.length > 0 && assetData.assets[0].has_video) {
            var grid = e2eVisibleGrid()
            var assetCell = grid ? grid.itemAtIndex(0) : null
            // the phone keeps panels in a bottom sheet: open it the way tapping a tool does,
            // or the cell is hidden and the drag never reaches it
            if (Theme.phone && !assetCell && !shell.sheet.opened) {
                shell.sheet.open()
                e2eDriver.wait(250)
                grid = e2eVisibleGrid()
                assetCell = grid ? grid.itemAtIndex(0) : null
            }
            if (!assetCell)
                return
            var target = shell.timeline.mapToItem(null, shell.timeline.width / 2,
                                                  shell.timeline.height / 2)
            e2eDrag(assetCell, target)
            if (Theme.phone) {
                shell.sheet.close()
                e2eDriver.settle()
            }
            e2eDriver.report("E2E dragged imported media to the timeline")
            e2eStage = 2
            e2eWait = 0
        } else if (e2eStage === 2 && project.clip_count > 0) {
            var clips = allClips()
            if (clips.length !== 1)
                return e2eFail("expected one imported clip")
            var selectedClip = String(clips[0].id)
            e2eTimer.stop()
            e2eDriver.report("E2E selected clip; checking layouts")
            e2eAction("select", { clips: [selectedClip] })
            e2eLayoutCheck(selectedClip)
            e2eDriver.report("E2E layout check complete")
            e2eAction("seek", { time: String(Math.floor(clips[0].duration / 2)) })
            shell.timeline.forceActiveFocus()
            e2eKey(Qt.Key_B, Qt.ControlModifier, "b")
            e2eStage = 3
            e2eWait = 0
            e2eTimer.start()
        } else if (e2eStage === 3 && project.clip_count >= 2) {
            e2eTimer.stop()
            var clip = allClips()[0]
            var rect = shell.timeline.clipRect(String(clip.id))
            if (!rect)
                return e2eFail("split clip has no timeline rectangle")
            var from = shell.timeline.mapToItem(null, rect.x + rect.width - 2, rect.y + rect.height / 2)
            var to = Qt.point(from.x - 24, from.y)
            shell.timeline.forceActiveFocus()
            e2eDriver.mouse(2, from.x, from.y, 0, 0)
            e2eDriver.mouse(0, from.x, from.y, 1, 0)
            for (var step = 1; step <= 6; step++)
                e2eDriver.mouse(2, from.x + (to.x - from.x) * step / 6, from.y, 1, 0)
            e2eDriver.mouse(1, to.x, to.y, 1, 0)
            e2eDriver.settle()
            if (registriesData.filters.length === 0)
                return e2eFail("no filter registry entries")
            e2eAction("apply_filter", { clip: String(clip.id), filter: registriesData.filters[0].id })
            var textResult = e2eAction("add_text", { text: "E2E title" })
            if (textResult.created.length === 0)
                return e2eFail("text clip was not created")
            var textClip = textResult.created[textResult.created.length - 1]
            var keyframeResult = e2eAction("set_keyframe", {
                clip: String(textClip), path: "transform.scale_x", value: 1
            })
            if (!keyframeResult.ok)
                return
            e2eKey(Qt.Key_Z, Qt.ControlModifier, "z")
            e2eKey(Qt.Key_Z, Qt.ControlModifier | Qt.ShiftModifier, "z")
            e2eAction("start_export", { output: e2eArg("output") })
            e2eStage = 4
            e2eWait = 0
            e2eTimer.start()
        } else if (e2eStage === 4 && exportData.state === "finished") {
            e2eAction("save_project", {})
            e2eTimer.stop()
            var log = e2eDriver.log()
            if (log !== "")
                return e2eFail("Qt logged warnings:\n" + log)
            e2eDriver.report("E2E PASS")
            Qt.callLater(Qt.quit)
        } else if (exportData.state === "failed") {
            e2eFail(exportData.error || "export failed")
        }
    }
    Timer {
        id: e2eTimer
        interval: 50
        repeat: true
        onTriggered: win.advanceE2e()
    }
    Component.onCompleted: {
        backend.setConfigDir(StandardPaths.writableLocation(StandardPaths.AppConfigLocation))
        if (Qt.application.arguments.indexOf("--selftest") >= 0)
            Qt.callLater(Qt.quit)
        else if (e2eArg("audit-shots") !== "")
            Qt.callLater(startAudit)
        else
            Qt.callLater(startE2e)
    }
    Connections {
        target: backend
        function onMessageChanged() {
            if (backend.message !== "")
                shell.toasts.show(backend.message, "error")
        }
        function onTimelineChanged() {
            shell.timeline.selection = timelineData.selection.clips.map(function (id) { return String(id) })
            shell.timeline.pixelsPerSecond = timelineData.pps
            shell.timeline.snapping = timelineData.snapping
        }
    }

    EditorShell {
        id: shell
        anchors.fill: parent
        projectName: project.name
        aspect: project.width / project.height
        fpsNum: project.fps_num
        fpsDen: project.fps_den
        duration: timelineData.duration
        playhead: timelineData.playhead
        playing: backend.playing
        pixelsPerSecond: timelineData.pps
        snapping: timelineData.snapping
        tracks: displayTimeline().tracks
        selection: timelineData.selection.clips.map(function (id) { return String(id) })
        markers: displayTimeline().markers
        canExport: project.clip_count > 0
        stageEmpty: project.clip_count === 0
        canSaveAs: !project.folder
        canUndo: historyData.can_undo
        canRedo: historyData.can_redo
        mediaSlot: mediaPanel
        detailsSlot: inspectorPanel
        stageSlot: Component {
            Image {
                anchors.fill: parent
                source: backend.previewUrl
                fillMode: Image.PreserveAspectFit
                cache: false
                asynchronous: true
            }
        }
        toolSlots: ({
            media: mediaPanel,
            filters: filterPanel,
            effects: effectPanel,
            text: textPanel,
            captions: captionPanel,
            audio: audioPanel,
            transitions: transitionPanel,
            stickers: stickerPanel,
            adjust: inspectorPanel
        })
        onPlayToggled: playing => act(playing ? "play" : "pause", {})
        onStepFramesRequested: frames => act("step_frames", { frames: frames })
        onSeekRequested: ticks => act("seek", { time: String(ticks) })
        onUndoRequested: act("undo", {})
        onRedoRequested: act("redo", {})
        onExportRequested: exportDialog.open()
        onImportRequested: importDialog.open()
        onRenameRequested: name => act("rename_project", { name: name })
        onNewRequested: act("new_project", { width: 1080, height: 1920 })
        onOpenRequested: openProjectDialog.open()
        onSaveRequested: project.folder ? act("save_project", {}) : saveProjectDialog.open()
        onSaveAsRequested: saveProjectDialog.open()
        timeline.onSelectionEdited: ids => act("select", { clips: ids, mode: "replace" })
        timeline.onSeekRequested: ticks => act("seek", { time: String(ticks) })
        timeline.onClipMoved: (clip, fromTrack, toTrack, start) =>
            act("move_clip", { clip: clip, track: toTrack, start: String(start), snap: timeline.snapping })
        timeline.onClipTrimmed: (clip, edge, start, duration) => {
            var old = TimelineMath.find(timeline.tracks, clip).clip
            var delta = edge === "start" ? start - old.start : start + duration - old.start - old.duration
            act("trim_clip", { clip: clip, edge: edge === "start" ? "head" : "tail",
                               delta: String(delta), snap: timeline.snapping })
        }
        timeline.onClipSplit: (clip, at) => {
            act("seek", { time: String(at) })
            act("split_at_playhead", { clip: clip })
        }
        timeline.onDeleteRequested: ids => act("delete_clips", { clips: ids })
        timeline.onMarkerRequested: at => act("add_marker", { time: String(at) })
        timeline.onSnappingChanged: act("set_snapping", { on: timeline.snapping })
        timeline.onPixelsPerSecondChanged: act("set_zoom", { pps: timeline.pixelsPerSecond })
    }

    Component {
        id: mediaPanel
        ColumnLayout {
            spacing: Theme.space2
            RowLayout {
                Layout.fillWidth: true
                Btn { text: "Import media"; icon: "plus"; name: "Import media"; onActivated: importDialog.open() }
                Btn { text: "Save as"; icon: "save"; name: "Save project as"; enabled: !project.folder; onActivated: saveProjectDialog.open() }
            }
            Progress {
                visible: exportData.state === "running"
                Layout.fillWidth: true
                value: exportData.fraction
                label: "Exporting"
                cancellable: true
                onCanceled: act("cancel_export", {})
            }
            Repeater {
                model: recentData
                delegate: Btn {
                    required property var modelData
                    Layout.fillWidth: true
                    visible: modelData.exists
                    text: modelData.name
                    name: "Open recent project " + modelData.name
                    onActivated: act("open_project", { folder: modelData.path })
                }
            }
            GridView {
                id: mediaGrid
                objectName: "media-grid"
                Layout.fillWidth: true
                Layout.fillHeight: true
                cellWidth: Theme.touch ? 144 : 128
                cellHeight: Theme.touch ? 120 : 104
                model: assetData.assets
                clip: true
                Accessible.name: "Media assets"
                delegate: MediaCell {
                    required property var modelData
                    width: GridView.view.cellWidth - Theme.space1
                    selected: String(modelData.id) === win.mediaSelection
                    source: modelData.poster || ""
                    kind: modelData.kind
                    title: modelData.name
                    duration: modelData.duration
                    missing: modelData.missing
                    onActivated: win.mediaSelection = String(modelData.id)
                    onOpened: act("add_to_timeline", { asset: String(modelData.id) })
                    onDragStarted: win.mediaSelection = String(modelData.id)
                    onDragDropped: (x, y) => win.addMediaAtDrop(x, y)
                }
            }
            Btn { id: addSelectedButton; text: "Add selected to timeline"; icon: "plus"; name: "Add selected media to timeline"
                  enabled: win.mediaSelection !== ""; onActivated: act("add_to_timeline", { asset: win.mediaSelection }) }
        }
    }
    Component {
        id: inspectorPanel
        ScrollView {
            clip: true
            contentWidth: availableWidth
            ColumnLayout {
                width: parent.width
                spacing: Theme.space2
                visible: inspectorData.clip !== null
                Repeater {
                    model: inspectorData.sections
                    delegate: Section {
                        required property var modelData
                        title: modelData.label
                        Layout.fillWidth: true
                        ColumnLayout {
                            width: parent.width
                            Repeater {
                                model: modelData.properties
                                delegate: RowLayout {
                                    required property var modelData
                                    Layout.fillWidth: true
                                    Txt { text: modelData.label; muted: true; Layout.fillWidth: true }
                                    Check {
                                        visible: modelData.type === "bool"
                                        name: modelData.label
                                        checked: modelData.value === true
                                        onToggled: value => act("set_property", {
                                            path: modelData.path, value: value
                                        })
                                    }
                                    Dropdown {
                                        visible: modelData.type === "choice"
                                        Layout.preferredWidth: Theme.space6 * 3 + Theme.space4
                                        name: modelData.label
                                        model: modelData.options
                                        current: modelData.options.indexOf(String(modelData.value))
                                        onPicked: (index, value) => act("set_property", {
                                            path: modelData.path, value: value
                                        })
                                    }
                                    Field {
                                        visible: modelData.type !== "bool" && modelData.type !== "choice"
                                        Layout.preferredWidth: Theme.space6 * 3 + Theme.space4
                                        name: modelData.label
                                        mono: modelData.type === "number" || modelData.type === "seconds"
                                        text: String(modelData.value)
                                        onAccepted: {
                                            var value = modelData.type === "number" || modelData.type === "seconds"
                                                    ? Number(text) : text
                                            act("set_property", { path: modelData.path, value: value })
                                        }
                                    }
                                    KeyframeDiamond {
                                        visible: modelData.keyframable
                                        keyframeState: modelData.key_here ? "on"
                                                : (modelData.keyframed ? "between" : "off")
                                        Accessible.name: "Toggle keyframe for " + modelData.label
                                        onToggled: act("toggle_keyframe", { path: modelData.path })
                                    }
                                }
                            }
                        }
                    }
                }
                EmptyState {
                    visible: inspectorData.clip === null
                    icon: "sliders-horizontal"
                    title: "Nothing selected"
                    hint: "Select a clip to edit it"
                }
            }
        }
    }
    Component {
        id: filterPanel
        ScrollView {
            ColumnLayout {
                width: parent.width
                Repeater {
                    model: registriesData.filters
                    delegate: Btn {
                        required property var modelData
                        Layout.fillWidth: true
                        text: modelData.name
                        name: "Apply filter " + modelData.name
                        enabled: inspectorData.clip !== null
                        onActivated: act("apply_filter", { filter: modelData.id })
                    }
                }
                Btn { text: "Remove filter"; name: "Remove filter"; enabled: inspectorData.filter !== null
                      onActivated: act("remove_filter", {}) }
            }
        }
    }
    Component {
        id: effectPanel
        ScrollView {
            ColumnLayout {
                width: parent.width
                Repeater {
                    model: registriesData.effects
                    delegate: Btn {
                        required property var modelData
                        Layout.fillWidth: true
                        text: modelData.name
                        name: "Add effect " + modelData.name
                        enabled: inspectorData.clip !== null
                        onActivated: act("add_effect", { effect: modelData.id })
                    }
                }
            }
        }
    }
    Component {
        id: textPanel
        ColumnLayout {
            Field { id: textValue; Layout.fillWidth: true; name: "Text to add"; text: "Text" }
            Btn { text: "Add text"; icon: "type"; name: "Add text clip"
                  onActivated: act("add_text", { text: textValue.text }) }
        }
    }
    Component {
        id: audioPanel
        ColumnLayout {
            Txt { text: "Audio assets are shown in Media."; muted: true }
            Btn { text: "Extract audio"; icon: "audio-lines"; name: "Extract audio from selected clip"
                  enabled: inspectorData.clip !== null; onActivated: act("extract_audio", {}) }
        }
    }
    Component {
        id: transitionPanel
        ScrollView {
            ColumnLayout {
                width: parent.width
                Repeater {
                    model: registriesData.transitions
                    delegate: Btn {
                        required property var modelData
                        Layout.fillWidth: true
                        text: modelData.name
                        name: "Apply transition " + modelData.name
                        enabled: inspectorData.clip !== null
                        onActivated: act("set_transition", {
                            edge: "head", kind: modelData.id, duration: String(modelData.default_duration)
                        })
                    }
                }
                Btn {
                    text: "Remove transition"
                    name: "Remove transition"
                    enabled: inspectorData.transition_in !== null
                    onActivated: act("remove_transition", { edge: "head" })
                }
            }
        }
    }
    Component {
        id: stickerPanel
        ColumnLayout {
            EmptyState {
                Layout.fillWidth: true
                icon: "sticker"
                title: "No bundled stickers"
                hint: "Import an image or video to use it as a sticker"
            }
            Btn {
                text: "Add selected as sticker"
                name: "Add selected media as sticker"
                enabled: win.mediaSelection !== ""
                onActivated: act("add_sticker", { asset: win.mediaSelection })
            }
        }
    }
    Component {
        id: captionPanel
        ColumnLayout {
            Btn { text: "Import captions"; icon: "captions"; name: "Import captions"
                  onActivated: captionImportDialog.open() }
            Dropdown {
                Layout.fillWidth: true
                name: "Caption format"
                model: registriesData.caption_formats
                current: registriesData.caption_formats.indexOf(win.captionFormat)
                onPicked: (index, value) => win.captionFormat = value
            }
            Btn { text: "Export captions"; icon: "download"; name: "Export captions"
                  enabled: timelineData.captions.length > 0; onActivated: captionExportDialog.open() }
            Btn { text: "Remove all captions"; name: "Remove all captions"
                  enabled: timelineData.captions.length > 0; onActivated: act("remove_all_captions", {}) }
            Repeater {
                model: timelineData.captions
                delegate: Txt {
                    required property var modelData
                    text: modelData.text
                    Layout.fillWidth: true
                }
            }
        }
    }

    FolderDialog {
        id: saveProjectDialog
        title: "Choose a project folder"
        onAccepted: {
            var path = selectedFolder.toString()
            act("save_project_as", { folder: path })
            backend.refresh()
            if (mediaAfterSave)
                importDialog.open()
            mediaAfterSave = false
        }
    }
    property bool mediaAfterSave: false
    FileDialog {
        id: importDialog
        title: "Import media"
        fileMode: FileDialog.OpenFiles
        nameFilters: ["Media files (*)"]
        onAccepted: {
            if (!project.folder) {
                mediaAfterSave = true
                saveProjectDialog.open()
            } else {
                act("import_media", { paths: selectedFiles.map(function (file) { return file.toString() }) })
            }
        }
    }
    FolderDialog {
        id: openProjectDialog
        title: "Open project folder"
        onAccepted: act("open_project", { folder: selectedFolder.toString() })
    }
    FileDialog {
        id: captionImportDialog
        title: "Import captions"
        fileMode: FileDialog.OpenFile
        nameFilters: ["Caption files (*.srt *.vtt *.lrc *.ass)"]
        onAccepted: act("import_captions", { path: selectedFile.toString() })
    }
    FileDialog {
        id: captionExportDialog
        title: "Export captions"
        fileMode: FileDialog.SaveFile
        onAccepted: act("export_captions", {
            format: win.captionFormat, path: selectedFile.toString()
        })
    }
    FileDialog {
        id: exportDialog
        title: "Export video"
        fileMode: FileDialog.SaveFile
        nameFilters: ["MP4 video (*.mp4)", "MOV video (*.mov)"]
        onAccepted: act("start_export", { output: selectedFile.toString() })
    }
    Shortcut { sequences: [ StandardKey.Save ]; onActivated: project.folder ? act("save_project", {}) : saveProjectDialog.open() }
    Shortcut { sequences: [ StandardKey.Open ]; onActivated: openProjectDialog.open() }
    Shortcut { sequences: [ StandardKey.New ]; onActivated: act("new_project", { width: 1080, height: 1920 }) }
}
