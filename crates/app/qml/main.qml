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
    title: project.name + " - reframe"

    Editor {
        id: backend
        onMediaPicked: (paths, failed) => win.mediaPicked(JSON.parse(paths), failed)
    }
    Updater { id: updater }
    readonly property var project: JSON.parse(backend.project)
    readonly property var timelineData: JSON.parse(backend.timeline)
    readonly property var teleprompterLive: JSON.parse(backend.teleprompter)
    readonly property var inspectorData: JSON.parse(backend.inspector)
    readonly property var assetData: JSON.parse(backend.assets)
    readonly property var historyData: JSON.parse(backend.history)
    readonly property var registriesData: JSON.parse(backend.registries)
    readonly property var exportData: JSON.parse(backend.exportStatus)
    readonly property var proxyData: JSON.parse(backend.proxyStatus)
    readonly property var transcribeData: JSON.parse(backend.transcribeStatus)
    readonly property var recentData: JSON.parse(backend.recent)
    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list"]
        onEntered: drag => drag.accept(Qt.CopyAction)
        onDropped: drop => win.dropFiles(drop.urls, drop.x, drop.y)
    }
    property var includedData: ({ installed: false, packs: [] })
    readonly property var includedEntries: {
        var entries = []
        if (!includedData.installed)
            return entries
        for (var p = 0; p < includedData.packs.length; p++) {
            var pack = includedData.packs[p]
            if (pack.kind === "template")
                continue
            for (var a = 0; a < pack.assets.length; a++) {
                var asset = pack.assets[a]
                entries.push({
                    key: asset.key,
                    name: asset.name,
                    pack: pack.id,
                    packName: pack.name,
                    icon: pack.kind === "audio" ? "audio-lines" : (pack.kind === "image" ? "image" : "pipette")
                })
            }
        }
        return entries
    }
    readonly property var shortcutData: JSON.parse(backend.shortcuts)
    property string shortcutConflictWarning: ""
    property string transitionEdge: "head"
    property string lastExportState: "idle"
    property string captionFormat: "srt"
    property int captionLane: 0
    property int captionImportLane: 0
    property string captionImportLanguage: ""
    property int captionExportLane: 0
    property var pendingExportOptions: null
    property int desktopRateMode: 0
    property int desktopCrf: 23
    property int desktopBitrateMbps: 12
    property int desktopShortSide: 0
    property real desktopUpscale: 1
    property bool desktopCover: false
    property bool desktopCoverAtPlayhead: false
    onExportDataChanged: {
        if (exportData.state === lastExportState)
            return
        lastExportState = exportData.state
        if (exportData.state === "finished" && !exportSheet.opened)
            shell.toasts.show("Export finished", "success")
        else if (exportData.state === "failed" && !exportSheet.opened)
            shell.toasts.show("Export failed: " + (exportData.error || "unknown error"), "error")
        else if (exportData.state === "cancelled" && !exportSheet.opened)
            shell.toasts.show("Export cancelled", "info")
    }
    readonly property var updateData: JSON.parse(updater.state)
    property string lastUpdatePhase: "idle"
    property int updateToast: 0
    onUpdateDataChanged: {
        if (updateData.phase === lastUpdatePhase)
            return
        lastUpdatePhase = updateData.phase
        if (updateData.phase === "available" && !updateDialog.opened)
            updateToast = shell.toasts.show("reframe " + updateData.latest + " is available", "info", "View")
    }
    property string mediaSelection: ""

    function act(action, args) {
        return JSON.parse(backend.invoke(action, JSON.stringify(args || ({}))))
    }
    // The sequences bound to the action `id` ("Ctrl+S" style strings; empty when unbound).
    function sequencesFor(id) {
        var keys = shortcutData.bindings[id]
        return keys === undefined ? [] : (Array.isArray(keys) ? keys : [keys])
    }
    function shortcutLabel(id) {
        for (var g = 0; g < shortcutData.groups.length; g++)
            for (var i = 0; i < shortcutData.groups[g].items.length; i++)
                if (shortcutData.groups[g].items[i].id === id)
                    return shortcutData.groups[g].items[i].label
        return id
    }
    function rebindShortcut(action, keys) {
        var result = act("rebind_shortcut", { action: action, keys: [keys] })
        if (!result.ok)
            return
        if (result.data.cleared.length > 0) {
            shortcutConflictWarning = keys + " was reassigned from "
                    + result.data.cleared[0].label + " to " + shortcutLabel(action) + "."
            shell.toasts.show(shortcutConflictWarning, "info")
        } else {
            shortcutConflictWarning = ""
        }
    }
    function resetShortcuts() {
        act("reset_shortcuts", {})
        shortcutConflictWarning = ""
    }
    function inspectorValue(path, fallback) {
        for (var i = 0; i < inspectorData.sections.length; i++)
            for (var j = 0; j < inspectorData.sections[i].properties.length; j++) {
                var prop = inspectorData.sections[i].properties[j]
                if (prop.path === path)
                    return prop.value
            }
        return fallback
    }
    function addMediaAtDrop(asset, x, y) {
        var point = shell.timeline.mapFromItem(null, x, y)
        if (point.x < 0 || point.y < 0
                || point.x > shell.timeline.width || point.y > shell.timeline.height)
            return
        var entry = assetData.assets.filter(function (item) { return String(item.id) === String(asset) })[0]
        var target = shell.timeline.dropAt(point.x, point.y, entry ? entry.kind : "")
        var args = { asset: asset }
        if (target) {
            args.start = String(target.start)
            if (target.track !== "")
                args.track = String(target.track)
        }
        act("add_to_timeline", args)
    }
    // Import: a phone offers its photo library and its files; elsewhere the file dialog opens.
    function requestImport() {
        if (backend.hasMediaPicker("photos"))
            importSheet.open()
        else
            importDialog.open()
    }
    function importFrom(kind) {
        if (!backend.pickMedia(kind))
            importDialog.open()
    }
    function mediaPicked(paths, failed) {
        if (failed > 0)
            shell.toasts.show(failed === 1 ? "1 item could not be loaded" : failed + " items could not be loaded", "error")
        importPaths(paths)
    }
    // Media is copied into the project folder, so an unsaved project is saved first and the
    // chosen files wait for it.
    property var pendingImport: []
    property var pendingDrop: null
    function importPaths(paths, drop) {
        if (paths.length === 0)
            return
        if (!project.folder) {
            pendingImport = paths
            pendingDrop = drop
            saveProjectDialog.open()
        } else {
            var result = act("import_media", { paths: paths })
            if (drop && result.ok)
                result.created.forEach(function (asset) { win.addMediaAtDrop(asset, drop.x, drop.y) })
        }
    }
    function dropFiles(urls, x, y) {
        var paths = urls.map(function (url) { return url.toString() })
        importPaths(paths, { x: x, y: y })
    }
    property string pendingIncluded: ""
    function importIncluded(key) {
        if (!project.folder) {
            pendingIncluded = key
            saveProjectDialog.open()
        } else {
            act("import_bundled", { key: key })
        }
    }
    // Filters, effects, transitions and the property tools act on a clip: with none selected, take
    // the one under the playhead (else the first), the way a phone user expects a tool to just work.
    function ensureClipSelected() {
        if (timelineData.selection.clips.length > 0)
            return
        var clips = allClips()
        var pick = null
        for (var i = 0; i < clips.length && pick === null; i++)
            if (timelineData.playhead >= clips[i].start && timelineData.playhead < clips[i].end)
                pick = clips[i]
        if (pick === null && clips.length > 0)
            pick = clips[0]
        if (pick !== null)
            act("select", { clips: [String(pick.id)] })
    }
    function uniqueExportPath(extension) {
        var name = project.name.replace(/[^A-Za-z0-9 _-]/g, "").trim() || "reframe export"
        var stamp = Qt.formatDateTime(new Date(), "yyyyMMdd-HHmmss")
        return StandardPaths.writableLocation(StandardPaths.MoviesLocation) + "/" + name + "-" + stamp + "." + extension
    }
    function startPhoneExport(options) {
        var extension = "mp4"
        for (var i = 0; i < registriesData.export_presets.length; i++)
            if (registriesData.export_presets[i].id === options.preset)
                extension = registriesData.export_presets[i].extension
        var args = Object.assign({ output: uniqueExportPath(extension) }, options)
        if (options.preset === "")
            delete args.preset
        act("start_export", args)
    }
    // the phone opens on its project list; the desktop and the end-to-end session go straight to the editor
    property string page: "editor"
    // keys (Space plays, Ctrl+Z undoes) must not reach the editor while the projects page is up
    onPageChanged: {
        if (page === "home")
            home.forceActiveFocus()
        else
            shell.forceActiveFocus()
    }
    // Replacing the open project (new, open) must never silently drop unsaved work: with changes
    // pending, ask first (save, discard or cancel), then run `proceed`.
    property var pendingReplace: null
    property bool saveThenReplace: false
    function guardedReplace(proceed) {
        if (!project.dirty) {
            proceed()
            return
        }
        pendingReplace = proceed
        discardDialog.open()
    }
    function finishReplace() {
        var proceed = pendingReplace
        pendingReplace = null
        if (proceed)
            proceed()
    }
    function saveFirst() {
        if (project.folder) {
            if (act("save_project", {}).ok)
                finishReplace()
            else
                pendingReplace = null
        } else {
            saveThenReplace = true
            saveProjectDialog.open()
        }
    }
    property int recoverableOps: 0
    // A crashed session leaves its edits in the journal; editing waits until they are recovered or discarded.
    function openEditorWith(result) {
        if (!result || !result.ok)
            return
        page = "editor"
        recoverableOps = result.data && result.data.recoverable_ops ? result.data.recoverable_ops : 0
        if (recoverableOps > 0)
            recoveryDialog.open()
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
    property real e2eDropTick: 0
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
    // Android has no stdout to read, so the scripted session also reports through the Qt log there
    // (logcat); on desktop stdout is the channel and a `qml:` line would count as a QML warning.
    function e2eLogForAndroid(line) {
        if (Qt.platform.os === "android")
            console.info("UITEST " + line)
    }
    function e2eFail(message) {
        e2eStage = -1
        e2eLogForAndroid("FAIL editor e2e: " + message)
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
        var rootItem = Theme.phone && shell.toolPanel.opened ? shell.toolPanel.contentItem : contentItem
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
    // Replacing a project with unsaved edits must ask first and, on Cancel, change nothing.
    function e2eReplaceGuard() {
        if (!project.dirty)
            return e2eFail("the edited session is not dirty")
        var clips = project.clip_count
        var replaced = false
        guardedReplace(function () { replaced = true })
        e2eDriver.wait(300)
        if (!discardDialog.opened || replaced)
            return e2eFail("replacing a dirty project did not ask first")
        discardDialog.close()
        e2eDriver.wait(300)
        if (replaced || project.clip_count !== clips || pendingReplace !== null)
            return e2eFail("cancelling the discard dialog changed the project")
        guardedReplace(function () { replaced = true })
        e2eDriver.wait(300)
        discardDialog.accept()
        e2eDriver.wait(300)
        if (!replaced)
            return e2eFail("discarding did not continue the replacement")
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
            win.width = width
            e2eDriver.settle()
        }
        e2eWidth = win.width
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
        if (e2eStage === 1 && assetData.assets.length > 0 && assetData.assets[0].has_video) {
            var grid = e2eVisibleGrid()
            var assetCell = grid ? grid.itemAtIndex(0) : null
            // the phone docks panels under the timeline: open it the way tapping a tool does,
            // or the cell is hidden and the drag never reaches it
            if (Theme.phone && !assetCell && !shell.toolPanel.opened) {
                shell.toolPanel.open()
                e2eDriver.wait(250)
                grid = e2eVisibleGrid()
                assetCell = grid ? grid.itemAtIndex(0) : null
            }
            if (!assetCell)
                return
            var dropX = Math.min(160, shell.timeline.laneWidth - 1)
            var dropY = Theme.rulerHeight + Theme.trackGap + Theme.trackHeight / 2
            var target = shell.timeline.mapToItem(null, shell.timeline.headerWidth + dropX, dropY)
            var frame = TimelineMath.frame(shell.timeline.fpsNum, shell.timeline.fpsDen)
            e2eDropTick = Math.round((dropX / timelineData.pps * TimelineMath.tps) / frame) * frame
            // The spine is magnetic by default: it would compact the dropped clip to 0, so the
            // session drops the way a user with the magnet off does, to check the exact tick.
            e2eAction("set_magnet", { on: false })
            e2eDrag(assetCell, target)
            if (Theme.phone) {
                shell.toolPanel.close()
                e2eDriver.settle()
            }
            e2eDriver.report("E2E dragged imported media to the timeline")
            e2eStage = 2
            e2eWait = 0
        } else if (e2eStage === 2 && project.clip_count > 0) {
            var clips = allClips()
            if (clips.length !== 1)
                return e2eFail("expected one imported clip")
            var mainTrack = timelineData.tracks.filter(function (track) { return track.kind === "main" })[0]
            if (String(clips[0].track) !== String(mainTrack.id) || clips[0].start !== e2eDropTick)
                return e2eFail("media drop placed at the wrong tick or track: track=" + clips[0].track
                                + " expected track=" + mainTrack.id + " start=" + clips[0].start
                                + " expected start=" + e2eDropTick)
            e2eAction("undo", {})
            if (project.clip_count !== 0)
                return e2eFail("undo did not remove the dropped clip")
            e2eAction("redo", {})
            if (project.clip_count !== 1 || allClips()[0].start !== e2eDropTick)
                return e2eFail("redo did not restore the dropped clip")
            e2eAction("set_magnet", { on: true })
            if (win.includedEntries.length === 0)
                return e2eFail("bundled starter assets are not installed")
            var bundled = e2eAction("import_bundled", { key: win.includedEntries[0].key })
            if (!bundled.ok || bundled.created.length !== 1)
                return e2eFail("included starter asset was not imported")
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
            // Rebinding split must move the key: the new key splits, the old one stops working,
            // and a reset brings the default back. This runs after the trim above on purpose:
            // its splits leave the first clip a sixteenth of the media, too short for the trim
            // drag to shorten further.
            var rebound = allClips()[0]
            var before = project.clip_count
            var rebind = e2eAction("rebind_shortcut", { action: "split", keys: ["Ctrl+G"] })
            if (rebind.data.cleared.length !== 0)
                return e2eFail("rebinding split cleared another action")
            e2eAction("seek", { time: String(Math.floor(rebound.duration / 4)) })
            shell.timeline.forceActiveFocus()
            e2eKey(Qt.Key_B, Qt.ControlModifier, "b")
            if (project.clip_count !== before)
                return e2eFail("the old split key still splits")
            if (shortcutData.bindings.split.join("|") !== "Ctrl+G")
                return e2eFail("the keymap snapshot did not publish the rebind")
            e2eKey(Qt.Key_G, Qt.ControlModifier, "g")
            if (project.clip_count !== before + 1)
                return e2eFail("the rebound split key did not split")
            e2eAction("reset_shortcuts", {})
            e2eAction("seek", { time: String(Math.floor(rebound.duration / 8)) })
            e2eKey(Qt.Key_B, Qt.ControlModifier, "b")
            if (project.clip_count !== before + 2)
                return e2eFail("resetting the keymap did not restore the default split key")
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
            e2eAction("set_teleprompter", {
                script: "E2E opening\nE2E next line", speed: 125, font_size: 64,
                mirror: true, countdown_seconds: 0
            })
            if (timelineData.teleprompter.script !== "E2E opening\nE2E next line")
                return e2eFail("teleprompter script was not persisted")
            var bilingualSrt = "1\n00:00:00,000 --> 00:00:01,000\nSegunda lengua\n"
            e2eAction("import_captions", {
                text: bilingualSrt, format: "srt", lane: 1, language: "es"
            })
            if (!timelineData.captions.some(function (cue) {
                return cue.lane === 1 && cue.text === "Segunda lengua"
            }))
                return e2eFail("second caption lane was not added")
            e2eKey(Qt.Key_Z, Qt.ControlModifier, "z")
            if (timelineData.captions.some(function (cue) { return cue.lane === 1 }))
                return e2eFail("undo did not remove the second caption lane")
            e2eKey(Qt.Key_Z, Qt.ControlModifier | Qt.ShiftModifier, "z")
            if (!timelineData.captions.some(function (cue) { return cue.lane === 1 }))
                return e2eFail("redo did not restore the second caption lane")
            e2eKey(Qt.Key_Z, Qt.ControlModifier, "z")
            e2eKey(Qt.Key_Z, Qt.ControlModifier | Qt.ShiftModifier, "z")
            var exportArgs = { output: e2eArg("output") }
            if (e2eArg("preset") !== "")
                exportArgs.preset = e2eArg("preset")
            e2eAction("start_export", exportArgs)
            e2eStage = 4
            e2eWait = 0
            e2eTimer.start()
        } else if (e2eStage === 4 && exportData.state === "finished") {
            e2eReplaceGuard()
            e2eAction("save_project", {})
            e2eTimer.stop()
            var log = e2eDriver.log()
            if (log !== "")
                return e2eFail("Qt logged warnings:\n" + log)
            e2eLogForAndroid("E2E PASS")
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
        // the scripted session gets its own config directory, so rebinding keys in the test
        // never touches the real user settings
        var e2eConfig = e2eArg("config")
        backend.setConfigDir(e2eConfig !== "" ? e2eConfig
                : StandardPaths.writableLocation(StandardPaths.AppConfigLocation))
        win.includedData = JSON.parse(backend.invoke("bundled_assets", "{}")).data
        if (Qt.application.arguments.indexOf("--selftest") >= 0) {
            Qt.callLater(Qt.quit)
        } else if (Qt.application.arguments.indexOf("--selftest-e2e") >= 0) {
            Qt.callLater(startE2e)
        } else {
            updater.setConfigDir(StandardPaths.writableLocation(StandardPaths.AppConfigLocation))
            if (LayoutClass.touchPrimary || LayoutClass.phone)
                page = "home"
        }
    }
    Connections {
        target: shell.toasts
        function onActionTriggered(id) {
            if (id === win.updateToast)
                updateDialog.open()
        }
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
        canvasSummary: project.width + " × " + project.height + " · " + Math.round(project.fps) + " fps"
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
        exportStatus: exportData
        onExportCancelRequested: act("cancel_export", {})
        updatesSupported: updateData.supported
        stageEmpty: project.clip_count === 0
        canSaveAs: !project.folder
        keySequences: shortcutData.bindings
        shortcutGroups: shortcutData.groups
        shortcutConflictWarning: win.shortcutConflictWarning
        canUndo: historyData.can_undo
        canRedo: historyData.can_redo
        mediaSlot: mediaPanel
        detailsSlot: inspectorPanel
        stageSlot: Component {
            Item {
                id: stageContent
                readonly property real canvasScale: project.width > 0 && project.height > 0
                                                    ? Math.min(width / project.width, height / project.height) : 1
                readonly property real canvasOriginX: (width - project.width * canvasScale) / 2
                readonly property real canvasOriginY: (height - project.height * canvasScale) / 2
                readonly property var geometry: inspectorData.stage
                Image {
                    anchors.fill: parent
                    source: backend.previewUrl
                    fillMode: Image.PreserveAspectFit
                    cache: false
                    asynchronous: true
                }
                TransformOverlay {
                    visible: geometry && geometry.clip && inspectorData.kind !== "audio"
                    reference: stageContent
                    x: geometry && geometry.clip ? canvasOriginX + geometry.clip.x * canvasScale - width / 2 : 0
                    y: geometry && geometry.clip ? canvasOriginY + geometry.clip.y * canvasScale - height / 2 : 0
                    width: geometry && geometry.clip ? geometry.clip.width * canvasScale : 0
                    height: geometry && geometry.clip ? geometry.clip.height * canvasScale : 0
                    rotation: geometry && geometry.clip ? geometry.clip.rotation : 0
                    onGestureStarted: act("begin_gesture", {})
                    onGestureEnded: act("end_gesture", {})
                    onTranslated: (dx, dy) => {
                        act("set_property", {path: "transform.position_x", value: Number(inspectorValue("transform.position_x", 0)) + dx / canvasScale})
                        act("set_property", {path: "transform.position_y", value: Number(inspectorValue("transform.position_y", 0)) + dy / canvasScale})
                    }
                    onScaled: (sx, sy) => {
                        act("set_property", {path: "transform.scale_x", value: Number(inspectorValue("transform.scale_x", 1)) * sx})
                        act("set_property", {path: "transform.scale_y", value: Number(inspectorValue("transform.scale_y", 1)) * sy})
                    }
                    onRotated: degrees => act("set_property", {path: "transform.rotation", value: Number(inspectorValue("transform.rotation", 0)) + degrees})
                    onCropped: (side, amount) => {
                        var path = "crop." + side
                        var sourceSize = side === "left" || side === "right" ? geometry.source_width : geometry.source_height
                        act("set_property", {path: path, value: Number(inspectorValue(path, 0)) + amount / (sourceSize * canvasScale)})
                    }
                }
                MaskOverlay {
                    visible: geometry && geometry.mask && inspectorData.mask
                    reference: stageContent
                    shape: inspectorData.mask && inspectorData.mask.shape === "rectangle" ? "rect" :
                           (inspectorData.mask ? inspectorData.mask.shape : "rect")
                    inverted: inspectorData.mask ? inspectorData.mask.invert : false
                    feather: Number(inspectorValue("mask.feather", 0))
                    roundness: inspectorData.mask ? inspectorData.mask.roundness : 0
                    x: geometry && geometry.mask ? canvasOriginX + geometry.mask.x * canvasScale - width / 2 : 0
                    y: geometry && geometry.mask ? canvasOriginY + geometry.mask.y * canvasScale - height / 2 : 0
                    width: geometry && geometry.mask ? geometry.mask.width * canvasScale : 0
                    height: geometry && geometry.mask ? geometry.mask.height * canvasScale : 0
                    rotation: geometry && geometry.mask ? geometry.mask.rotation : 0
                    onGestureStarted: act("begin_gesture", {})
                    onGestureEnded: act("end_gesture", {})
                    onTranslated: (dx, dy) => {
                        act("set_property", {path: "mask.center_x", value: Number(inspectorValue("mask.center_x", 0.5)) + dx / (geometry.source_width * canvasScale)})
                        act("set_property", {path: "mask.center_y", value: Number(inspectorValue("mask.center_y", 0.5)) + dy / (geometry.source_height * canvasScale)})
                    }
                    onResized: (dw, dh) => {
                        act("set_property", {path: "mask.width", value: Number(inspectorValue("mask.width", 1)) + dw / (geometry.source_width * canvasScale)})
                        act("set_property", {path: "mask.height", value: Number(inspectorValue("mask.height", 1)) + dh / (geometry.source_height * canvasScale)})
                    }
                    onRotated: degrees => act("set_property", {path: "mask.rotation", value: Number(inspectorValue("mask.rotation", 0)) + degrees})
                    onFeatherAdjusted: delta => act("set_property", {path: "mask.feather", value: Number(inspectorValue("mask.feather", 0)) + delta * 100 / (Math.min(geometry.source_width, geometry.source_height) * canvasScale)})
                    onRoundnessAdjusted: delta => act("set_property", {path: "mask.roundness", value: Number(inspectorValue("mask.roundness", 0)) + delta})
                }
            }
        }
        toolSlots: ({
            media: mediaPanel,
            filters: filterPanel,
            effects: effectPanel,
            text: textPanel,
            captions: captionPanel,
            teleprompter: teleprompterPanel,
            audio: audioPanel,
            transitions: transitionPanel,
            animations: animationPanel,
            mask: maskPanel,
            chroma: chromaPanel,
            canvas: canvasPanel,
            stickers: stickerPanel,
            adjust: inspectorPanel,
            speed: inspectorPanel,
            volume: inspectorPanel,
            smart: smartPanel
        })
        onPlayToggled: playing => act(playing ? "play" : "pause", {})
        onStepFramesRequested: frames => act("step_frames", { frames: frames })
        onSeekRequested: ticks => act("seek", { time: String(ticks) })
        onUndoRequested: act("undo", {})
        onRedoRequested: act("redo", {})
        onExportRequested: Theme.touch ? exportSheet.open() : exportOptionsDialog.open()
        onImportRequested: win.requestImport()
        onRenameRequested: name => act("rename_project", { name: name })
        onNewRequested: Theme.phone ? newProjectSheet.open()
                : win.guardedReplace(function () { act("new_project", { width: 1080, height: 1920 }) })
        onDuplicateRequested: act("duplicate_clips", {})
        onBackRequested: win.page = "home"
        onShortcutRebindRequested: (action, keys) => win.rebindShortcut(action, keys)
        onShortcutsResetRequested: win.resetShortcuts()
        onToolPicked: id => {
            if (["adjust", "speed", "volume", "filters", "effects", "transitions",
                 "animations", "mask", "chroma"].indexOf(id) >= 0)
                win.ensureClipSelected()
        }
        onOpenRequested: openProjectDialog.open()
        onUpdatesRequested: updateDialog.open()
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
        timeline.onTrackSwitched: (track, prop, value) =>
            act("set_track_switch", { track: track, switch: prop, on: value })
        timeline.onMarkerRequested: at => act("add_marker", { time: String(at) })
        timeline.onSnappingChanged: act("set_snapping", { on: timeline.snapping })
        timeline.onPixelsPerSecondChanged: act("set_zoom", { pps: timeline.pixelsPerSecond })
    }

    Component {
        id: mediaPanel
        MediaPanel {
            assets: assetData.assets
            included: win.includedEntries
            selectedId: win.mediaSelection
            recent: recentData
            exportStatus: exportData
            canSaveAs: !project.folder
            onImportRequested: win.requestImport()
            onSaveAsRequested: saveProjectDialog.open()
            onIncludedImported: key => win.importIncluded(key)
            onAssetSelected: id => win.mediaSelection = id
            onAssetAdded: id => {
                win.mediaSelection = id
                act("add_to_timeline", { asset: id })
            }
            onAssetDropped: (id, x, y) => win.addMediaAtDrop(id, x, y)
            onRecentOpened: path => win.guardedReplace(function () { win.openEditorWith(act("open_project", { folder: path })) })
            onExportCancelRequested: act("cancel_export", {})
        }
    }
    Component {
        id: inspectorPanel
        InspectorPanel {
            inspector: inspectorData
            focusSection: shell.tool === "speed" ? "speed" : (shell.tool === "volume" ? "audio" : "")
            onPropertyEdited: (path, value) => act("set_property", { path: path, value: value })
            onKeyframeToggled: path => act("toggle_keyframe", { path: path })
        }
    }
    Component {
        id: smartPanel
        ScrollArea {
            id: smart
            name: "Smart tools"
            property var candidates: []
            property var templates: []
            readonly property bool hasClip: !!inspectorData.clip
            // runs an action and confirms success; failures arrive as error toasts from the backend
            function run(action, args, done) {
                var result = win.act(action, args || ({}))
                if (result.ok && done !== "")
                    shell.toasts.show(done, "success")
                return result
            }
            ColumnLayout {
                width: smart.width - Theme.space3
                spacing: Theme.space2
                Btn { Layout.fillWidth: true; text: "Stabilize selected clip"; enabled: smart.hasClip
                    onActivated: smart.run("stabilize", {}, "Stabilized the selected clip") }
                Btn { Layout.fillWidth: true; text: "Deflicker selected clip"; enabled: smart.hasClip
                    onActivated: smart.run("deflicker", {}, "Deflickered the selected clip") }
                Btn { Layout.fillWidth: true; text: "Half-speed selected clip"; enabled: smart.hasClip
                    onActivated: smart.run("slowmo", {}, "Set the selected clip to half speed") }
                Btn { Layout.fillWidth: true; text: "Auto reframe 9:16"; enabled: smart.hasClip
                    onActivated: smart.run("auto_reframe", { aspect: 9 / 16 }, "Reframed the selected clip to 9:16") }
                Btn { Layout.fillWidth: true
                    text: inspectorData.clip && inspectorData.clip.cutout ? "Turn cutout off" : "Turn cutout on"
                    enabled: smart.hasClip
                    onActivated: smart.run("set_cutout", { on: !(inspectorData.clip && inspectorData.clip.cutout) }, "") }
                Btn { Layout.fillWidth: true; text: "Match colour to selected media"; enabled: smart.hasClip && !!win.mediaSelection
                    onActivated: smart.run("color_match", { reference: win.mediaSelection }, "Matched the colour to the selected media") }
                Btn { Layout.fillWidth: true; text: "Add beat markers"; enabled: smart.hasClip
                    onActivated: smart.run("beat_markers", {}, "Added beat markers") }
                Btn { Layout.fillWidth: true; text: "Remove silences"; enabled: smart.hasClip
                    onActivated: smart.run("remove_silences", {}, "Removed the silences") }
                Btn { Layout.fillWidth: true; text: "Auto-cut to selected media"; enabled: !!win.mediaSelection
                    onActivated: smart.run("auto_cut", { music: win.mediaSelection }, "Auto-cut to the selected media") }
                Btn { Layout.fillWidth: true; text: "Find shorts in selected media"; enabled: !!win.mediaSelection
                    onActivated: {
                        var result = smart.run("find_shorts", { asset: win.mediaSelection }, "")
                        smart.candidates = result.ok ? (result.data.candidates || []) : []
                        if (result.ok && smart.candidates.length === 0)
                            shell.toasts.show("No shorts found in that media", "info")
                    } }
                Repeater {
                    model: smart.candidates
                    delegate: Btn {
                        required property var modelData
                        Layout.fillWidth: true
                        text: "Add short · " + Math.round(modelData.score * 100) + "%"
                        onActivated: smart.run("add_short", {
                            asset: win.mediaSelection,
                            start: String(modelData.start), end: String(modelData.end)
                        }, "Added the short to the timeline")
                    }
                }
                Btn { Layout.fillWidth: true; text: "Transcribe selected media"; enabled: !!win.mediaSelection
                    onActivated: smart.run("transcribe", { asset: win.mediaSelection }, "Transcribing") }
                Txt {
                    Layout.fillWidth: true
                    text: transcribeData.state === "running"
                        ? "Transcribing " + transcribeData.done + " of " + transcribeData.total
                        : transcribeData.state === "failed" ? transcribeData.error : ""
                    visible: text !== ""
                    wrapMode: Text.WordWrap
                }
                Progress {
                    Layout.fillWidth: true
                    value: transcribeData.fraction
                    visible: transcribeData.state === "running"
                    label: "Transcribing"
                    cancellable: true
                    onCanceled: win.act("cancel_transcription", {})
                }
                Btn { Layout.fillWidth: true; text: "Generate proxies"
                    onActivated: smart.run("generate_proxies", {}, "Generating proxies") }
                Txt {
                    Layout.fillWidth: true
                    text: proxyData.state === "running"
                        ? "Proxying " + proxyData.count + " of " + proxyData.totalAssets
                        : proxyData.state === "failed" ? proxyData.error : ""
                    visible: text !== ""
                    wrapMode: Text.WordWrap
                }
                Progress {
                    Layout.fillWidth: true
                    value: proxyData.fraction
                    visible: proxyData.state === "running"
                    label: "Proxies"
                    cancellable: true
                    onCanceled: win.act("cancel_proxies", {})
                }
                Toggle { text: "Use proxies"; checked: proxyData.useProxies
                    onToggled: on => win.act("set_use_proxies", { on: on }) }
                Btn { Layout.fillWidth: true; text: "Record voice-over"; enabled: !backend.recording
                    onActivated: smart.run("start_voiceover", {}, "Recording voice-over") }
                Btn { Layout.fillWidth: true; text: "Stop voice-over"; enabled: backend.recording
                    onActivated: smart.run("stop_voiceover", {}, "Added the voice-over to the timeline") }
                Btn { Layout.fillWidth: true; text: "Cancel voice-over"; enabled: backend.recording
                    onActivated: smart.run("cancel_voiceover", {}, "Voice-over cancelled") }
                Btn { Layout.fillWidth: true; text: "Load user templates"
                    onActivated: {
                        var result = smart.run("list_templates", {}, "")
                        smart.templates = result.ok ? (result.data.templates || []) : []
                        if (result.ok && smart.templates.length === 0)
                            shell.toasts.show("No user templates found", "info")
                    } }
                Repeater {
                    model: smart.templates
                    delegate: Btn {
                        required property var modelData
                        Layout.fillWidth: true
                        text: "Apply template: " + modelData.name
                        onActivated: smart.run("apply_template", { path: modelData.path, fills: {} }, "Applied the template")
                    }
                }
            }
        }
    }
    Component {
        id: filterPanel
        LookPanel {
            name: "Filters"
            icon: "blend"
            noneLabel: "None"
            showAmount: true
            hasClip: inspectorData.clip !== null
            model: registriesData.filters
            current: inspectorData.filter ? inspectorData.filter.id : ""
            amount: inspectorData.filter ? inspectorData.filter.amount : 1
            onPicked: id => act("apply_filter", { filter: id })
            onCleared: act("remove_filter", {})
            onAmountMoved: v => act("apply_filter", { filter: inspectorData.filter.id, intensity: v })
        }
    }
    Component {
        id: effectPanel
        ColumnLayout {
            spacing: Theme.space2
            LookPanel {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.rowTall * 4
                name: "Effects"
                icon: "sparkles"
                hasClip: inspectorData.clip !== null
                model: registriesData.effects
                onPicked: id => act("add_effect", { effect: id })
            }
            EffectParams {
                Layout.fillWidth: true
                Layout.fillHeight: true
                effects: inspectorData.effects
                onPropertyEdited: (path, value) => act("set_property", { path: path, value: value })
                onKeyframeToggled: path => act("toggle_keyframe", { path: path })
                onRemoveRequested: uid => act("remove_effect", { uid: uid })
            }
        }
    }
    Component {
        id: transitionPanel
        ColumnLayout {
            spacing: Theme.space2
            Segmented {
                Layout.fillWidth: true
                name: "Transition edge"
                model: [{value: "head", label: "In"}, {value: "tail", label: "Out"}]
                selection: win.transitionEdge === "head" ? 0 : 1
                onPicked: (index, value) => win.transitionEdge = value
            }
            LookPanel {
                Layout.fillWidth: true
                Layout.fillHeight: true
                name: "Transitions"
                icon: "split"
                noneLabel: "None"
                hasClip: inspectorData.clip !== null
                hint: "Select a clip to edit its transition"
                model: registriesData.transitions
                current: {
                    var t = win.transitionEdge === "head" ? inspectorData.transition_in : inspectorData.transition_out
                    return t ? t.id : ""
                }
                onPicked: id => {
                    act("set_transition", { edge: win.transitionEdge, kind: id })
                }
                onCleared: act("remove_transition", { edge: win.transitionEdge })
            }
        }
    }
    Component {
        id: animationPanel
        AnimationPanel {
            inspector: inspectorData
            inOut: registriesData.animations_in_out
            loops: registriesData.animations_loop
            onAnimationPicked: (slot, animation) => act("set_animation", { slot: slot, animation: animation })
            onAnimationCleared: slot => act("remove_animation", { slot: slot })
        }
    }
    Component {
        id: maskPanel
        MaskPanel {
            inspector: inspectorData
            shapes: registriesData.mask_shapes
            onShapePicked: shape => act("set_mask", { shape: shape })
            onCleared: act("remove_mask", {})
            onPropertyEdited: (path, value) => act("set_property", { path: path, value: value })
        }
    }
    Component {
        id: chromaPanel
        ChromaPanel {
            inspector: inspectorData
            onToggleRequested: enabled => act(enabled ? "set_chroma_key" : "remove_chroma_key", {})
            onPropertyEdited: (path, value) => act("set_property", { path: path, value: value })
        }
    }
    Component {
        id: canvasPanel
        CanvasPanel {
            project: win.project
            presets: registriesData.aspect_presets
            assets: assetData.assets
            onAspectPicked: id => act("set_aspect", { preset: id })
            onBackgroundPicked: background => act("set_background", { background: background })
        }
    }
    Component {
        id: textPanel
        TextPanel {
            presets: registriesData.text_presets
            onAddRequested: (text, preset) => {
                var args = { text: text }
                if (preset !== "")
                    args.preset = preset
                act("add_text", args)
            }
        }
    }
    Component {
        id: audioPanel
        AudioPanel {
            hasClip: inspectorData.clip !== null
            onImportRequested: win.requestImport()
            onExtractRequested: act("extract_audio", {})
        }
    }
    Component {
        id: stickerPanel
        StickerPanel {
            canAdd: win.mediaSelection !== ""
            onAddRequested: act("add_sticker", { asset: win.mediaSelection })
            onImportRequested: win.requestImport()
        }
    }
    Component {
        id: captionPanel
        CaptionPanel {
            formats: registriesData.caption_formats
            format: win.captionFormat
            cues: timelineData.captions
            fpsNum: project.fps_num
            fpsDen: project.fps_den
            lane: win.captionLane
            onFormatPicked: f => win.captionFormat = f
            onLanePicked: lane => win.captionLane = lane
            onImportRequested: (lane, language) => {
                win.captionImportLane = lane
                win.captionImportLanguage = language
                captionImportDialog.open()
            }
            onExportRequested: lane => {
                win.captionExportLane = lane
                captionExportDialog.open()
            }
            onAddCueRequested: (text, lane, language) => {
                var args = { text: text, lane: lane }
                if (language !== "") args.language = language
                act("add_cue", args)
            }
            onCueTextEdited: (id, text) => act("update_cue", { cue: id, text: text })
            onCueTimeEdited: (id, start, end) => act("update_cue", { cue: id, start: start, end: end })
            onCueSplitRequested: id => act("split_cue", { cue: id })
            onCueMergeRequested: id => act("merge_cues", { cue: id })
            onCueRemoveRequested: id => act("remove_cue", { cue: id })
            onCueStyleEdited: (id, style) => act("style_cues", { cues: [id], style: style })
            onRemoveAllRequested: act("remove_all_captions", {})
        }
    }
    Component {
        id: teleprompterPanel
        TeleprompterPanel {
            settings: timelineData.teleprompter
            live: teleprompterLive
            playing: backend.playing
            onSettingsEdited: values => act("set_teleprompter", values)
            onPlayRequested: playing => act(playing ? "play" : "pause", {})
            onPresentRequested: teleprompterPresent.open()
        }
    }

    TeleprompterPresent {
        id: teleprompterPresent
        script: timelineData.teleprompter.script
        fontSize: timelineData.teleprompter.font_size
        mirror: timelineData.teleprompter.mirror
        positionLines: teleprompterLive.position_lines
        countdownSeconds: teleprompterLive.countdown_seconds
        playing: backend.playing
        playhead: backend.playhead
        duration: timelineData.duration
        fpsNum: project.fps_num
        fpsDen: project.fps_den
        onPlayRequested: playing => act(playing ? "play" : "pause", {})
        onSeekRequested: ticks => act("seek", { time: String(ticks) })
    }

    // ---- the phone's start page and sheets ----------------------------------------------------------
    ProjectHome {
        id: home
        anchors.fill: parent
        recent: recentData
        resumeName: project.dirty || project.clip_count > 0 ? project.name : ""
        resumeUnsaved: project.dirty
        opacity: win.page === "home" ? 1 : 0
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: Theme.durationMed; easing.type: Theme.easing } }
        onResumeRequested: win.page = "editor"
        onNewRequested: newProjectSheet.open()
        onOpenRequested: openProjectDialog.open()
        onRecentOpened: path => win.guardedReplace(function () { win.openEditorWith(act("open_project", { folder: path })) })
    }
    NewProjectSheet {
        id: newProjectSheet
        presets: registriesData.aspect_presets
        onCreated: (width, height) => win.guardedReplace(function () {
            win.openEditorWith(act("new_project", { width: width, height: height }))
        })
    }
    ExportSheet {
        id: exportSheet
        status: exportData
        presets: registriesData.export_presets
        resolutions: registriesData.export_resolutions
        frameRates: registriesData.export_frame_rates.map(function (f) { return Math.round(f) })
        canvasWidth: project.width
        canvasHeight: project.height
        canvasFps: project.fps
        playheadTicks: String(timelineData.playhead)
        destination: "Saved to the Movies folder on this device"
        onStartRequested: options => win.startPhoneExport(options)
        onCancelRequested: act("cancel_export", {})
    }

    Modal {
        id: exportOptionsDialog
        title: "Export video"
        acceptText: "Choose file"
        onAccepted: {
            win.pendingExportOptions = {
                short_side: win.desktopUpscale > 1 || win.desktopShortSide === 0 ? undefined : win.desktopShortSide,
                crf: win.desktopRateMode === 0 ? win.desktopCrf : undefined,
                bitrate_kbps: win.desktopRateMode === 1 ? win.desktopBitrateMbps * 1000 : undefined,
                upscale: win.desktopUpscale > 1 ? win.desktopUpscale : undefined,
                cover: win.desktopCover,
                cover_time: win.desktopCover && win.desktopCoverAtPlayhead ? String(timelineData.playhead) : undefined
            }
            exportDialog.open()
        }
        Column {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            spacing: Theme.space3
            Txt {
                text: win.desktopUpscale > 1 ? "Output resolution (the upscale sets the size)" : "Output resolution"
                muted: true; small: true; font.weight: Font.Medium
            }
            Dropdown {
                width: parent.width
                enabled: win.desktopUpscale === 1
                name: "Output resolution"
                current: [0, 480, 720, 1080, 1440, 2160].indexOf(win.desktopShortSide)
                model: [{ value: 0, label: "Canvas size" }, { value: 480, label: "480p" },
                        { value: 720, label: "720p" }, { value: 1080, label: "1080p" },
                        { value: 1440, label: "1440p" }, { value: 2160, label: "2160p" }]
                onPicked: (index, value) => win.desktopShortSide = value
            }
            Txt { text: "Rate control"; muted: true; small: true; font.weight: Font.Medium }
            Segmented {
                width: parent.width
                name: "Rate control"
                selection: win.desktopRateMode
                model: [{ value: "crf", label: "Quality (CRF)" }, { value: "bitrate", label: "Bitrate" }]
                onPicked: index => win.desktopRateMode = index
            }
            Segmented {
                visible: win.desktopRateMode === 0
                width: parent.width
                name: "CRF quality"
                selection: [18, 23, 28].indexOf(win.desktopCrf)
                model: [{ value: 18, label: "High" }, { value: 23, label: "Balanced" }, { value: 28, label: "Smaller" }]
                onPicked: (index, value) => win.desktopCrf = value
            }
            ParamSlider {
                visible: win.desktopRateMode === 1
                width: parent.width
                label: "Target bitrate"
                from: 1
                to: 60
                step: 1
                value: win.desktopBitrateMbps
                suffix: " Mbps"
                onMoved: value => win.desktopBitrateMbps = value
            }
            Txt { text: "Classical upscale (Lanczos-3 + edge-aware sharpening)"; muted: true; small: true; font.weight: Font.Medium }
            Dropdown {
                width: parent.width
                name: "Classical upscale"
                current: [1, 1.5, 2, 3, 4].indexOf(win.desktopUpscale)
                model: [{ value: 1, label: "Off" }, { value: 1.5, label: "1.5x" },
                        { value: 2, label: "2x" }, { value: 3, label: "3x" }, { value: 4, label: "4x" }]
                onPicked: (index, value) => win.desktopUpscale = value
            }
            Check {
                text: "Embed a cover frame"
                checked: win.desktopCover
                onToggled: checked => win.desktopCover = checked
            }
            Segmented {
                visible: win.desktopCover
                width: parent.width
                name: "Cover frame time"
                selection: win.desktopCoverAtPlayhead ? 1 : 0
                model: [{ value: "first", label: "First frame" }, { value: "playhead", label: "Playhead" }]
                onPicked: index => win.desktopCoverAtPlayhead = index === 1
            }
        }
    }
    FolderDialog {
        id: saveProjectDialog
        title: "Choose a project folder"
        onAccepted: {
            var path = selectedFolder.toString()
            var saved = act("save_project_as", { folder: path })
            backend.refresh()
            if (win.saveThenReplace) {
                win.saveThenReplace = false
                if (saved.ok)
                    win.finishReplace()
                else
                    win.pendingReplace = null
            }
            var waiting = win.pendingImport
            var drop = win.pendingDrop
            win.pendingImport = []
            win.pendingDrop = null
            if (saved.ok)
                win.importPaths(waiting, drop)
            var includedKey = win.pendingIncluded
            win.pendingIncluded = ""
            if (saved.ok && includedKey !== "")
                act("import_bundled", { key: includedKey })
        }
        onRejected: {
            win.saveThenReplace = false
            win.pendingReplace = null
            win.pendingImport = []
            win.pendingDrop = null
            win.pendingIncluded = ""
        }
    }
    ImportSheet {
        id: importSheet
        onPhotosRequested: win.importFrom("photos")
        onFilesRequested: win.importFrom("files")
    }
    FileDialog {
        id: importDialog
        title: "Import media"
        fileMode: FileDialog.OpenFiles
        nameFilters: ["Media files (*)"]
        onAccepted: win.importPaths(selectedFiles.map(function (file) { return file.toString() }))
    }
    FolderDialog {
        id: openProjectDialog
        title: "Open project folder"
        onAccepted: {
            var folder = selectedFolder.toString()
            win.guardedReplace(function () { win.openEditorWith(act("open_project", { folder: folder })) })
        }
    }
    FileDialog {
        id: captionImportDialog
        title: "Import captions"
        fileMode: FileDialog.OpenFile
        nameFilters: ["Caption files (*.srt *.vtt *.lrc *.ass)"]
        onAccepted: {
            var args = { path: selectedFile.toString(), lane: win.captionImportLane }
            if (win.captionImportLanguage !== "") args.language = win.captionImportLanguage
            act("import_captions", args)
        }
    }
    FileDialog {
        id: captionExportDialog
        title: "Export captions"
        fileMode: FileDialog.SaveFile
        defaultSuffix: win.captionFormat
        onAccepted: act("export_captions", {
            format: win.captionFormat, lane: win.captionExportLane, path: selectedFile.toString()
        })
    }
    FileDialog {
        id: exportDialog
        title: "Export video"
        fileMode: FileDialog.SaveFile
        nameFilters: ["MP4 video (*.mp4)", "MOV video (*.mov)"]
        onAccepted: {
            var args = Object.assign({}, win.pendingExportOptions || {}, { output: selectedFile.toString() })
            win.pendingExportOptions = null
            act("start_export", args)
        }
    }
    UpdateDialog {
        id: updateDialog
        status: updateData
        onCheckRequested: updater.check()
        onInstallRequested: updater.install()
        onAutoCheckToggled: on => updater.setAutoCheck(on)
        // quitting must not drop unsaved work: the usual guard runs before the restart
        onRestartRequested: {
            updateDialog.close()
            win.guardedReplace(function () {
                if (updater.restart())
                    Qt.quit()
            })
        }
    }
    Shortcut { sequences: win.sequencesFor("save"); onActivated: project.folder ? act("save_project", {}) : saveProjectDialog.open() }
    Shortcut { sequences: win.sequencesFor("open"); onActivated: openProjectDialog.open() }
    Shortcut { sequences: win.sequencesFor("new")
               onActivated: win.guardedReplace(function () { act("new_project", { width: 1080, height: 1920 }) }) }
    Modal {
        id: discardDialog
        title: "Discard unsaved changes?"
        acceptText: "Discard"
        destructive: true
        onRejected: win.pendingReplace = null
        onAccepted: win.finishReplace()
        Column {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            spacing: Theme.space3
            Txt {
                width: parent.width
                text: "\u201C" + project.name + "\u201D has changes that are not saved. Save it first, or discard the changes."
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Btn {
                width: parent.width
                text: "Save first"
                icon: "save"
                onActivated: {
                    // closing reports a rejection, which would forget what was pending
                    var pending = win.pendingReplace
                    discardDialog.close()
                    win.pendingReplace = pending
                    win.saveFirst()
                }
            }
        }
    }
    Modal {
        id: recoveryDialog
        title: "Recover unsaved edits?"
        acceptText: "Recover"
        rejectText: "Decide later"
        onAccepted: {
            var result = win.act("recover_project", {})
            if (result.ok)
                shell.toasts.show(result.data.applied === 1 ? "Recovered 1 edit" : "Recovered " + result.data.applied + " edits", "success")
        }
        Column {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            spacing: Theme.space3
            Txt {
                width: parent.width
                text: "\u201C" + project.name + "\u201D has " + win.recoverableOps
                      + (win.recoverableOps === 1 ? " edit" : " edits")
                      + " from a session that closed unexpectedly. Recover them, or discard them to continue from the last save."
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Btn {
                width: parent.width
                text: "Discard the edits"
                icon: "trash"
                variant: "destructive"
                onActivated: {
                    recoveryDialog.close()
                    var result = win.act("discard_recovery", {})
                    if (result.ok)
                        shell.toasts.show("Discarded the unsaved edits", "info")
                }
            }
        }
    }
}
