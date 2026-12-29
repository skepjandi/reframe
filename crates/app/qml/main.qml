import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import QtCore
import org.reframe.app

ApplicationWindow {
    id: win
    visible: false // shown in its place once that is known (`showInPlace`)
    width: WindowPlace.preferred.width
    height: WindowPlace.preferred.height
    minimumWidth: 360
    minimumHeight: Theme.phone || scripted ? 480 : 560 // the picture and one track need that much
    color: Theme.ground
    // unsaved changes, as other programs of the system mark them
    title: (!project.dirty ? qsTr("%1 - reframe") : Qt.platform.os === "osx" ? qsTr("%1 - reframe — Edited") : qsTr("*%1 - reframe")).arg(project.name)
    flags: WindowChrome.flags
    topPadding: WindowChrome.custom ? 0 : undefined // the top bar reaches under the window's buttons
    // the native half of the frame looks for these by name (cpp/window_chrome_*)
    property size nativeButtons: Qt.size(0, 0)
    property alias maximizeHovered: windowFrame.maximizeHovered
    property alias maximizeRect: windowFrame.maximizeRect
    // the phone's layout has a bar of its own, which goes below the one of a narrow desktop window
    readonly property real titleStrip: Theme.phone ? WindowChrome.height : 0
    WindowFrame {
        id: windowFrame
        nativeButtons: win.nativeButtons
    }

    Editor {
        id: backend
        onMediaPicked: (paths, failed) => win.mediaPicked(JSON.parse(paths), failed)
        onExportKept: (place, failed) => exportSheet.kept = { place: place, failed: failed }
        onMediaShared: count => {
            shareSheet.count = count
            shareSheet.open()
        }
    }
    Updater { id: updater }
    readonly property var project: JSON.parse(backend.project)
    TimelineStore {
        id: timelineStore
        Component.onCompleted: apply(backend.timeline)
    }
    readonly property var timelineData: timelineStore.current
    readonly property var playheadData: JSON.parse(backend.playhead)
    // Playback was late even at the lowest quality, and there are no small copies yet to play instead.
    property bool tooHeavy: false
    onPlayheadDataChanged: if (playheadData.load === "behind" && !proxyData.useProxies)
        tooHeavy = true
    readonly property var zoomData: JSON.parse(backend.zoom)
    readonly property var agentStatus: JSON.parse(backend.agentStatus)
    readonly property var agentSettings: JSON.parse(backend.agentSettings)
    readonly property var making: JSON.parse(backend.making)
    ChatStore {
        id: chatStore
        onAnnounced: text => shell.Accessible.announce(text, Accessible.Polite)
    }
    // The assistant's action; what went wrong is told in words.
    function agent(action, args) {
        var result = JSON.parse(backend.agent(action, JSON.stringify(args || ({}))))
        if (!result.ok)
            shell.toasts.show(ChatText.setup[result.error] ? ChatText.setup[result.error].title : Format.told(result.error), "error")
        return result
    }
    // Chat or Edit, remembered for each project. Without a provider a project opens in Edit.
    property string workspace: "edit"
    // What was typed where the project began is the first message. It stays there when it cannot be sent.
    function tellAgent(text) {
        pickWorkspace("chat")
        chatStore.draft = text
        if (agent("send", { text: text, without: [] }).ok)
            chatStore.draft = ""
    }
    function pickWorkspace(id) {
        workspace = id
        var all = JSON.parse(layoutSettings.workspaces || "{}")
        if (project.folder)
            all[project.folder] = id
        layoutSettings.workspaces = JSON.stringify(all)
    }
    function restoreWorkspace() {
        var last = JSON.parse(layoutSettings.workspaces || "{}")[project.folder || ""]
        workspace = last || (agentStatus.ready === "ready" ? "chat" : "edit")
    }
    readonly property string projectPlace: project.folder || ""
    onProjectPlaceChanged: Qt.callLater(restoreWorkspace)
    function fileUrl(path) {
        var plain = path.replace(/\\/g, "/")
        return "file://" + (plain.startsWith("/") ? "" : "/") + encodeURI(plain).replace(/[?#]/g, encodeURIComponent)
    }
    function openLink(address) {
        if (/^https?:\/\//i.test(address))
            Qt.openUrlExternally(address)
    }
    function showChanges(turn) {
        var result = agent("changes", { turn: turn })
        if (!result.ok)
            return
        if (result.result.clips.length === 0)
            shell.toasts.show(qsTr("This turn changed no clip that is still there"), "info")
        else
            act("select", { clips: result.result.clips.map(String), mode: "replace" })
    }
    readonly property var selectionData: JSON.parse(backend.selection)
    readonly property var teleprompterLive: JSON.parse(backend.teleprompter)
    readonly property var inspectorData: JSON.parse(backend.inspector)
    readonly property var assetData: JSON.parse(backend.assets)
    readonly property var historyData: JSON.parse(backend.history)
    readonly property var registriesData: named(JSON.parse(backend.registries), Language.shown)
    // The registries with their names in the shown language. Ids stay.
    function named(data, language) {
        if (Array.isArray(data))
            return data.map(function (item) { return typeof item === "object" ? named(item, language) : item })
        var out = ({})
        for (var key in data) {
            var value = data[key]
            var shown = typeof value === "string" && ["name", "label", "category", "description"].indexOf(key) >= 0 && (data.id !== undefined || key !== "name")
            out[key] = shown ? Language.of(value, language) : value !== null && typeof value === "object" ? named(value, language) : value
        }
        return out
    }
    readonly property var exportData: JSON.parse(backend.exportStatus)
    readonly property var proxyData: JSON.parse(backend.proxyStatus)
    readonly property var importData: JSON.parse(backend.importStatus)
    onImportDataChanged: if (importData.state === "finished") finishImport(importData)
    readonly property var transcribeData: JSON.parse(backend.transcribeStatus)
    readonly property var recentData: JSON.parse(backend.recent)
    readonly property var smartData: JSON.parse(backend.smartStatus)
    Settings {
        id: layoutSettings
        category: "layout"
        location: (win.e2eArg("config") !== "" ? "file://" + win.e2eArg("config")
                : StandardPaths.writableLocation(StandardPaths.AppConfigLocation)) + "/layout.ini"
        property string panes: ""
        // the workspace last used in each project
        property string workspaces: "{}"
        // "" follows the system
        property string language: ""
        // where the window was: {x, y, width, height, maximized}
        property string place: ""
        // of the canvas for pictures
        property bool rulers: true
        property real grid: 0
        Component.onCompleted: Language.choose(win.e2eArg("language") || language)
    }
    // From right to left where the language is read that way. Time, pictures and curves are not.
    LayoutMirroring.enabled: Language.mirrored
    LayoutMirroring.childrenInherit: true
    Connections {
        target: LayoutStore
        function onSaved() { layoutSettings.panes = LayoutStore.toJson() }
    }
    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list"]
        onEntered: drag => drag.accept(Qt.CopyAction)
        onDropped: drop => win.dropFiles(drop.urls, drop.x, drop.y)
    }
    property var includedData: ({ installed: false, packs: [] })
    property var licencesData: ({ installed: false, components: [] })
    readonly property var includedEntries: {
        var entries = []
        if (!includedData.installed)
            return entries
        for (var p = 0; p < includedData.packs.length; p++) {
            var pack = includedData.packs[p]
            for (var a = 0; a < pack.assets.length; a++) {
                var asset = pack.assets[a]
                entries.push({
                    key: asset.key,
                    name: asset.name,
                    file: asset.file,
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
    property string captionOpened: "" // the one that is open in the panel and marked on the timeline
    onCaptionOpenedChanged: shell.timeline.selectedCaption = captionOpened
    function moveCue(id, clip, start, end) {
        act("update_cue", { cue: id, clip: clip, start_ticks: String(start), end_ticks: String(end) })
    }
    property int captionImportLane: 0
    property string captionImportLanguage: ""
    property int captionExportLane: 0
    property var pendingExport: null
    // where the last file was saved in this session
    property string saveFolder: String(StandardPaths.writableLocation(StandardPaths.MoviesLocation))
    // The project's name as a file name.
    function fileStem() {
        return project.name.replace(/[\\/:*?"<>|\x00-\x1f]/g, "").replace(/^\.+/, "").trim() || qsTr("reframe export")
    }
    // The file a save panel starts with, in the last folder used.
    function suggestedFile(extension) { return saveFolder + "/" + encodeURIComponent(fileStem() + "." + extension) }
    function fileIn(folder, extension) { return String(folder) + "/" + encodeURIComponent(fileStem() + "." + extension) }
    function exportTimeline(place) {
        var result = act("export_timeline", Object.assign({ draw: timelineExportOptions.draw }, place))
        if (result.ok) {
            timelineReport.drawing = result.data.drawing
            timelineReport.lost = result.data.lost
            timelineReport.open()
        }
    }
    function rememberFolder(file) { saveFolder = String(file).replace(/\/[^\/]*$/, "") }
    // the parts of the project an export can cover: all of it, or the selected clips' span
    readonly property var exportRanges: {
        var out = [{ label: qsTr("Whole timeline"), start: 0, end: timelineData.duration }]
        var chosen = allClips().filter(function (c) { return selectionData.clips.indexOf(c.id) >= 0 })
        if (chosen.length > 0)
            out.push({
                label: chosen.length === 1 ? qsTr("Selected clip") : qsTr("Selected clips"),
                start: chosen.reduce(function (t, c) { return Math.min(t, c.start) }, chosen[0].start),
                end: chosen.reduce(function (t, c) { return Math.max(t, c.end) }, 0)
            })
        if (chosen.length === 1)
            out.push({ label: qsTr("Selected clip, on its own"), clip: chosen[0].id })
        return out
    }
    readonly property string shareSystem: ["ios", "android"].indexOf(Qt.platform.os) >= 0 ? Qt.platform.os : ""
    property bool ownExport: false
    onExportDataChanged: {
        if (exportData.state === lastExportState)
            return
        lastExportState = exportData.state
        // only what the user exported from here; the exports of an agent stay in the project
        var phoneExport = shareSystem !== "" && ownExport && exportData.state === "finished"
        if (exportData.state !== "running")
            ownExport = false
        if (phoneExport) {
            exportSheet.kept = null
            if (shareSystem === "android" && !backend.keepExport())
                exportSheet.kept = { place: "", failed: 0 }
            exportSheet.resultPending = true
            exportSheet.open()
        } else if (exportData.state === "finished" && !exportSheet.opened)
            tellExported(exportData.output || "")
        else if (exportData.state === "failed" && stillExport !== null)
            stillProblems.open()
        else if (exportData.state === "failed" && !exportSheet.opened)
            shell.toasts.show(qsTr("Export failed: %1").arg(Format.told(exportData.error) || qsTr("unknown error")), "error")
        else if (exportData.state === "cancelled" && !exportSheet.opened)
            shell.toasts.show(qsTr("Export cancelled"), "info")
        if (exportData.state === "finished" && exportData.notes.length > 0) {
            lost.lines = exportData.notes
            lost.open()
        }
    }
    // Where each finished export went, by the message that says so.
    property var exportedFiles: ({})
    function tellExported(path) {
        var name = path.replace(/^.*[\\/]/, "")
        var id = shell.toasts.show(name === "" ? qsTr("Export finished") : qsTr("Exported “%1”").arg(name), "success",
                                   name === "" || Theme.touch ? [] : [qsTr("Show in folder"), qsTr("Open")], true)
        exportedFiles[id] = path
    }
    // Pictures of the project that are not in the video. The player shows the open one in its place.
    readonly property var openStill: project.open_still || null
    // ---- the canvas of a picture
    // A photo or a design has nothing on its timeline: it stays away until somebody asks for it.
    readonly property bool canHideTimeline: project.kind !== "video" && project.clip_count === 0 && project.recovery_pending === 0 && openStill !== null
    property bool timelineShown: false
    // where each picture was looked at last, while the app runs
    property var looks: ({})
    property real lookedAt: 0
    readonly property real openStillId: openStill !== null ? openStill.id : 0
    onOpenStillIdChanged: {
        if (lookedAt > 0)
            looks[lookedAt] = shell.player.look.state()
        lookedAt = openStillId
        shell.player.look.restore(looks[openStillId])
        lookSoon()
    }
    function lookSoon() { Qt.callLater(sendLook) }
    function sendLook() {
        var part = openStill !== null ? shell.player.look.part() : null
        if (part !== null)
            act("look_at", part)
    }
    Connections {
        target: shell.player.look
        function onPlaceChanged() { win.lookSoon() }
        function onStageChanged() { win.lookSoon() }
        function onDensityChanged() { win.lookSoon() }
    }
    function lookAtSelection() {
        var box = graphic !== null ? graphic.around : null
        if (box === null)
            return
        // around a turned box, too
        var turn = box.rotation * Math.PI / 180, cos = Math.abs(Math.cos(turn)), sin = Math.abs(Math.sin(turn))
        var width = box.width * cos + box.height * sin, height = box.width * sin + box.height * cos
        shell.player.look.show(box.x - width / 2, box.y - height / 2, width, height)
    }
    function canvasKey(id) {
        var tools = { canvas_select: "select", canvas_rectangle: "rectangle", canvas_ellipse: "ellipse", canvas_pen: "pen", canvas_text: "text" }
        if (tools[id]) drawTool = tools[id]
        else if (id === "canvas_fit") shell.player.look.fit()
        else if (id === "canvas_actual") shell.player.look.zoomTo(1)
        else if (id === "canvas_selection") lookAtSelection()
    }
    function openMade(made) {
        if (made.ok)
            act("open_still", { still: made.created[0] })
    }
    function removePicture(id) {
        var at = project.stills.findIndex(function (still) { return still.id === id })
        var next = project.stills[at + 1] || project.stills[at - 1]
        if (id === openStillId && next)
            act("open_still", { still: next.id })
        act("remove_still", { still: id })
    }
    readonly property var shownCanvas: openStill || project
    property var stillPurposes: []
    property var stillExport: null // what is being written: {stills, folder, anyway, replace}
    function openStills() {
        stillPurposes = named(act("still_purposes", {}).data, Language.shown)
        stillsDialog.templates = named(act("templates", {}).data.templates, Language.shown)
        stillsDialog.open()
    }
    property string cameraData: "none" // kept for this session only: a place should not go out by habit
    // A design or a photo is asked how; the pictures of a video go as they are for.
    function askForPictures(id, all) {
        if (project.stills.length > 0)
            pictureExport.start(id, all)
    }
    function exportStills(stills) {
        stillExport = Array.isArray(stills) ? { stills: stills } : stills
        if (project.stills.length === 0)
            return
        if (Theme.touch)
            startStillExport({ folder: uniqueExportPath("pictures").replace(/\.pictures$/, "") })
        else
            stillFolderDialog.open()
    }
    function startStillExport(more) {
        var wanted = Object.assign({ camera: cameraData }, stillExport, more)
        stillExport = null
        if (act("export_stills", wanted).ok) {
            stillExport = wanted
            ownExport = true
        }
    }
    readonly property var updateData: JSON.parse(updater.state)
    property string lastUpdatePhase: "idle"
    property int updateToast: 0
    onUpdateDataChanged: {
        if (updateData.phase === lastUpdatePhase)
            return
        lastUpdatePhase = updateData.phase
        if (updateData.phase === "available" && !updateDialog.opened)
            updateToast = shell.toasts.show(qsTr("reframe %1 is available").arg(updateData.latest), "info", [qsTr("View")])
    }
    // smart tools: the outcome of the one that just ended
    property string lastSmartState: "idle"
    property var shorts: []
    onSmartDataChanged: {
        var state = smartData.state, tool = smartData.tool
        if (state === lastSmartState)
            return
        lastSmartState = state
        var data = smartData.data || ({})
        if (state === "failed") {
            shell.toasts.show(Format.told(smartData.error) || qsTr("The tool failed"), "error")
        } else if (state === "finished") {
            if (tool === "take_apart" && data.lines) {
                flatDialog.found = data
                flatDialog.open()
            } else if (tool === "find_shorts") {
                shorts = data.candidates || []
                shell.toasts.show(shorts.length === 0 ? qsTr("No shorts found in that media")
                        : shorts.length === 1 ? qsTr("Found 1 short") : qsTr("Found %n shorts", "", shorts.length), "info")
            } else {
                shell.toasts.show(({
                    stabilize: qsTr("Stabilized the clip"), deflicker: qsTr("Removed the flicker"),
                    auto_reframe: qsTr("The clip follows its subject"), color_match: qsTr("Matched the colour"),
                    beat_markers: qsTr("Added beat markers"), remove_silences: qsTr("Removed the silences"),
                    auto_cut: qsTr("Cut the videos to the music"),
                    pick_thing: qsTr("The thing is ready"),
                    take_apart: (data.still_in_the_picture || []).length > 0
                                ? qsTr("The picture is in layers. Not turned into text: %1").arg(data.still_in_the_picture.join(", "))
                                : qsTr("The picture is in layers"),
                    living_photo: data.layers === 2 ? qsTr("The photo moves in two layers")
                                : data.model ? qsTr("The photo moves")
                                : qsTr("The photo moves. No clear subject was found in it")
                })[tool] || qsTr("Done"), "success")
                if (data.model)
                    offerModels([data.model], "start_smart", { tool: tool })
            }
        }
    }
    function startSmart(tool) {
        var args = { tool: tool }
        if (tool === "auto_reframe")
            args.aspect = project.width / project.height
        else if (tool === "color_match")
            args.reference = mediaSelection
        else if (tool === "auto_cut")
            args.music = mediaSelection
        else if (tool === "find_shorts") {
            args.asset = mediaSelection
            shorts = []
        }
        act("start_smart", args)
    }
    readonly property var transcribeTarget: {
        // the selected clip's media, else the media chosen in the pool
        var clip = allClips().filter(function (c) { return c.id === inspectorData.clip })[0]
        if (clip && clip.has_audio && clip.asset !== null)
            return { asset: String(clip.asset) }
        var asset = assetData.assets.filter(function (a) { return String(a.id) === mediaSelection && a.has_audio })[0]
        return asset ? { asset: String(asset.id) } : null
    }
    function transcribe(target) {
        if (target !== null && act("transcribe", target).ok)
            shell.toasts.show(qsTr("Transcribing the speech"), "info")
    }
    property string lastTranscribeState: "idle"
    onTranscribeDataChanged: {
        if (transcribeData.state === lastTranscribeState)
            return
        lastTranscribeState = transcribeData.state
        if (transcribeData.state === "finished")
            shell.toasts.show(transcribeData.cues === 1 ? qsTr("Added 1 caption") : qsTr("Added %n captions", "", transcribeData.cues), "success")
        else if (transcribeData.state === "failed")
            shell.toasts.show(Format.told(transcribeData.error) || qsTr("The transcription failed"), "error")
    }
    readonly property bool canRecord: Qt.platform.os !== "ios" && Qt.platform.os !== "android"
    function record(on) {
        if (on) {
            // the project plays along from the playhead, so the voice lands on the picture
            if (act("start_voiceover", {}).ok && playheadData.playhead < timelineData.duration)
                act("play", {})
        } else {
            act("pause", {})
            if (act("stop_voiceover", {}).ok)
                shell.toasts.show(qsTr("Added the voice-over to the timeline"), "success")
        }
    }
    // The fonts a text can use. Finding the installed ones takes a moment, so only once needed.
    property var fontFamilies: []
    readonly property bool wantsFonts: inspectorData.kind === "text"
    readonly property int importedFonts: assetData.assets.filter(function (item) { return item.kind === "font" }).length
    onWantsFontsChanged: if (fontFamilies.length === 0) _loadFonts()
    onImportedFontsChanged: {
        fontFamilies = []
        _loadFonts()
    }
    // For panels that offer fonts without a text being selected.
    function needFonts() {
        if (fontFamilies.length === 0)
            Qt.callLater(function () { win.fontFamilies = act("fonts", {}).data.families || [] })
    }
    function _loadFonts() {
        if (wantsFonts)
            Qt.callLater(function () { win.fontFamilies = act("fonts", {}).data.families || [] })
    }
    // Looks of the project by the names of the included ones, not by those of their files.
    readonly property var projectLooks: assetData.assets.filter(function (a) { return a.kind === "lut" }).map(function (a) {
        var own = includedEntries.filter(function (e) { return e.file.split("/").pop() === a.name })[0]
        return Object.assign({}, a, { file: a.name, name: own ? own.name : a.name.replace(/\.cube$/i, "") })
    })
    // Assets imported from the included packs, so using a sticker twice does not copy it twice.
    property var includedAssets: ({})
    function includedAsset(key) {
        var known = includedAssets[key]
        if (known && assetData.assets.some(function (a) { return String(a.id) === known }))
            return known
        var result = act("import_bundled", { key: key })
        if (!result.ok || result.created.length === 0)
            return ""
        var next = Object.assign({}, includedAssets)
        next[key] = String(result.created[0])
        includedAssets = next
        return next[key]
    }
    // Media lives in the project folder, so an unsaved project is saved first.
    property var afterSave: null
    function withFolder(proceed) {
        if (project.folder) {
            proceed()
        } else if (libraryFolder !== "") {
            if (act("save_project_as", {}).ok)
                proceed()
        } else {
            afterSave = proceed
            askForFolder()
        }
    }
    // Phones and tablets have no folders to choose from: every project is kept in the app's storage.
    readonly property string libraryFolder: e2eArg("library") !== "" ? e2eArg("library")
            : Qt.platform.os === "ios" ? StandardPaths.writableLocation(StandardPaths.DocumentsLocation) + "/Projects"
            : Qt.platform.os === "android" ? StandardPaths.writableLocation(StandardPaths.AppDataLocation) + "/Projects" : ""
    property int savedToast: 0
    function tellSaved() {
        shell.toasts.dismiss(savedToast)
        savedToast = shell.toasts.show(qsTr("Saved"), "success")
    }
    function save() {
        if (!project.folder)
            saveAs()
        else if (act("save_project", {}).ok)
            tellSaved()
    }
    // a dialog that cannot make a folder stops everybody who has none yet, so a new one is suggested instead
    function askForFolder() { backend.nativeDialogs ? saveProjectDialog.open() : projectPlaceDialog.start() }
    property var placeFor: null // what the folder is for, when it is not for the open project
    function saveProjectIn(folder) {
        if (placeFor !== null) {
            var proceed = placeFor
            placeFor = null
            proceed(folder)
            return
        }
        var saved = act("save_project_as", { folder: folder })
        var next = afterSave
        afterSave = null
        if (saved.ok)
            tellSaved()
        if (saved.ok && next)
            next()
        else if (!saved.ok)
            pendingReplace = null
    }
    function saveAs() {
        if (libraryFolder === "")
            askForFolder()
        else if (act("save_project_as", {}).ok)
            shell.toasts.show(qsTr("Saved as “%1”").arg(project.folder.split("/").pop()), "success")
    }
    // the open project changed: nothing chosen in the old one means anything in the new one
    readonly property string projectFolder: project.folder || ""
    onProjectFolderChanged: { mediaSelection = ""; shorts = []; includedAssets = ({}) }
    function removeAsset(id) {
        if (act("remove_asset", { asset: id }).ok && mediaSelection === id)
            mediaSelection = ""
    }
    property bool cropping: false
    property bool pickingColor: false // for the chroma key
    readonly property bool pointing: pickingColor || Colors.asking
    Binding { target: Colors; property: "pickable"; value: win.page === "editor" && !shell.player.stageEmpty }
    // Notes on the picture. One about a moment is shown for a second.
    property bool pinning: false
    readonly property var pinsNow: {
        var at = playheadData.playhead, second = Format.secondsToTicks(1), number = 0, out = []
        for (var i = 0; i < timelineData.pins.length; i++) {
            var pin = timelineData.pins[i]
            if (pin.answer !== null)
                continue
            number++
            if (at >= pin.from && at < Math.max(pin.to, pin.from + second))
                out.push({ pin: pin, number: number })
        }
        return out
    }
    // Opens the chat with these words, for the user to go on.
    function askAbout(words) {
        pickWorkspace("chat")
        chatStore.draft = words + " " + chatStore.draft
    }
    function selectedNames() {
        var found = agent("find", { text: "" })
        if (!found.ok)
            return ""
        var clips = found.result.things.filter(function (thing) { return thing.kind === "clip" })
        return clips.slice(0, selectionData.clips.length).map(function (thing) { return thing.token }).join(" ")
    }
    function placeNote(on) {
        if (on && project.clip_count === 0) {
            shell.toasts.show(qsTr("Add something to the timeline first"), "info")
            return
        }
        if (on)
            act("pause", {})
        pinning = on
    }
    readonly property bool canCrop: inspectorData.stage !== null && ["video", "image"].indexOf(inspectorData.kind) >= 0
    onCanCropChanged: if (!canCrop) cropping = false
    // The scopes cost time for every picture, so they are measured only while they can be seen.
    property bool scopesWanted: false
    function _toolShown(id) { return shell.tool === id && !shell.chatting && (!Theme.phone || shell.toolPanel.opened) }
    readonly property bool measuring: scopesWanted && _toolShown("color")
    onMeasuringChanged: act("set_scopes", { on: measuring })
    readonly property bool hdrProject: !!project.color && project.color.range === "hdr"
    property bool hdrWindowWanted: false
    readonly property string previewGeneration: backend.previewUrl.toString().split("/").pop()
    property bool markingHighlights: false
    readonly property var hdrView: ({ window: hdrWindowWanted && hdrProject, marks: markingHighlights && hdrProject })
    onHdrViewChanged: act("set_hdr_view", hdrView)
    Loader {
        id: hdrLoader
        // it is made anew on another screen
        function renew() { active = false; active = Qt.binding(() => win.hdrView.window) }
        active: win.hdrView.window
        sourceComponent: HdrWindow {
            visible: true
            generation: win.previewGeneration
            aspect: win.project.width / win.project.height
            onScreenMoved: Qt.callLater(hdrLoader.renew)
            onDismissed: win.hdrWindowWanted = false
        }
    }
    readonly property bool canvasShown: _toolShown("canvas")
    onCanvasShownChanged: if (!canvasShown && project.tried_color) act("try_color", {})
    property bool windowedMaximized: false
    function setFullscreen(on) {
        if (on)
            windowedMaximized = visibility === Window.Maximized
        shell.fullscreen = on
        if (on)
            showFullScreen()
        else if (windowedMaximized)
            showMaximized()
        else
            showNormal()
    }
    property string mediaSelection: ""

    function recoverEdits() {
        var result = act("recover_project", {})
        if (result.ok)
            shell.toasts.show(result.data.applied === 1 ? qsTr("Recovered 1 edit") : qsTr("Recovered %n edits", "", result.data.applied), "success")
    }
    function discardRecovery() {
        if (act("discard_recovery", {}).ok)
            shell.toasts.show(qsTr("Discarded the unsaved edits"), "info")
    }

    function act(action, args) {
        var result = JSON.parse(backend.invoke(action, JSON.stringify(args || ({}))))
        if (!result.ok && result.data && result.data.recovery)
            recoveryDialog.open()
        if (!result.ok && result.data && result.data.offer) {
            modelOffer.wanted = { action: action, args: args || ({}), folder: project.folder || "", models: result.data.offer.models }
            modelOffer.offer = result.data.offer
            modelOffer.open()
        }
        return result
    }
    // Something worked without a model that would make it better.
    function offerModels(models, action, args) {
        var offer = act("model_offer", { models: models }).data
        if (!offer)
            return
        modelOffer.wanted = { action: action, args: args, folder: project.folder || "", models: offer.models }
        modelOffer.offer = offer
        modelOffer.open()
    }
    // The result stays until the project is closed; only a changed project is checked again by itself.
    function checkEdit() {
        var about = openStill !== null ? openStill.clip : null
        var same = checkDialog.report && checkDialog.report.revision === project.revision && (checkDialog.report.still || null) === (about || null)
        if (checkDialog.check.state !== "running" && !same
                && !act("check_edit", {}).ok)
            return
        checkDialog.open()
    }
    readonly property var onDeviceModels: JSON.parse(backend.models)
    onOnDeviceModelsChanged: goOnWithModels()
    // What waits for the models that are being downloaded: {action, args, folder, models}.
    property var waitsForModels: null
    function goOnWithModels() {
        var waits = waitsForModels
        if (waits === null)
            return
        var mine = onDeviceModels.models.filter(function (m) { return waits.models.indexOf(m.id) >= 0 })
        var some = function (state) { return mine.some(function (m) { return m.state === state }) }
        if (some("running") || some("waiting"))
            return
        waitsForModels = null
        if (some("failed")) {
            modelSettingsDialog.open()
        } else if (mine.every(function (m) { return m.state === "installed" })) {
            modelSettingsDialog.close()
            if (waits.folder === (project.folder || ""))
                act(waits.action, waits.args)
        }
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
            shortcutConflictWarning = qsTr("%1 was reassigned from %2 to %3.").arg(keys)
                    .arg(result.data.cleared[0].label).arg(shortcutLabel(action))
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
    // Where something dropped at a point of the window lands on the timeline, for each kind of
    // media; null outside the timeline.
    function dropTargets(x, y) {
        var point = shell.timeline.mapFromItem(null, x, y)
        if (point.x < 0 || point.y < 0
                || point.x > shell.timeline.width || point.y > shell.timeline.height)
            return null
        var targets = {}
        var kinds = ["video", "audio", "image", "lut", "font", ""]
        for (var i = 0; i < kinds.length; i++)
            targets[kinds[i]] = shell.timeline.dropAt(point.x, point.y, kinds[i])
        return targets
    }
    function addMediaAtDrop(assets, x, y) {
        addMediaTo(assets, dropTargets(x, y))
    }
    function addMediaTo(assets, targets) {
        if (!targets)
            return
        var entry = assetData.assets.filter(function (item) { return String(item.id) === String(assets[0]) })[0]
        var target = targets[entry ? entry.kind : ""]
        var args = { assets: assets }
        if (target) {
            args.start = String(target.start)
            if (target.track !== "")
                args.track = String(target.track)
        }
        act("add_to_timeline", args)
    }
    // Import: a phone offers its photo library and its files; elsewhere the file dialog opens.
    function requestImport() {
        photoWanted = null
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
            shell.toasts.show(failed === 1 ? qsTr("1 item could not be loaded") : qsTr("%n items could not be loaded", "", failed), "error")
        if (photoWanted === null)
            importPaths(paths, null, true)
        else if (paths.length > 0)
            startPhoto(photoWanted, paths[0])
    }
    // Media is copied into the project folder, so an unsaved project is saved first and the
    // chosen files wait for it.
    // It arrives in the background; what was dropped is placed where it was dropped once it is there.
    property var importTargets: ({})
    function importPaths(paths, drop, picked) {
        var drawn = paths.filter(function (path) { return /\.(svg|lottie|json|html?|zip)$/i.test(path) })
        if (drawn.length > 0)
            withFolder(function () { vectorDialog.start(drawn) })
        paths = paths.filter(function (path) { return drawn.indexOf(path) < 0 })
        if (paths.length === 0)
            return
        var targets = drop ? dropTargets(drop.x, drop.y) : null
        withFolder(function () {
            var result = act("start_import", { paths: paths, picked: picked === true })
            if (!result.ok)
                return
            importTargets[result.data.batch] = targets
            // a file that is refused at once ends the batch before anybody waits for it
            if (importData.state === "finished" && importData.batch === result.data.batch)
                finishImport(importData)
        })
    }
    function finishImport(done) {
        if (!(done.batch in importTargets))
            return
        var targets = importTargets[done.batch]
        delete importTargets[done.batch]
        if (done.failed.length > 0)
            shell.toasts.show(done.failed.length === 1 ? qsTr("%1 was not imported: %2").arg(done.failed[0].path.replace(/^.*[\\/]/, "")).arg(Format.told(done.failed[0].error))
                    : qsTr("%n files were not imported. First: %1", "", done.failed.length).arg(Format.told(done.failed[0].error)), "error")
        if (done.created.length === 0)
            return
        // a phone has no media pool in view to drag from: what was picked goes on the timeline
        if (targets)
            addMediaTo(done.created, targets)
        else if (Theme.phone)
            act("add_to_timeline", { assets: done.created })
    }
    function dropFiles(urls, x, y) {
        var paths = urls.map(function (url) { return url.toString() })
        importPaths(paths, { x: x, y: y })
    }
    // Filters, effects, transitions and the property tools act on a clip: with none selected, take
    // the one under the playhead (else the first), the way a phone user expects a tool to just work.
    function ensureClipSelected() {
        if (selectionData.clips.length > 0)
            return
        var clips = allClips()
        var pick = null
        for (var i = 0; i < clips.length && pick === null; i++)
            if (playheadData.playhead >= clips[i].start && playheadData.playhead < clips[i].end)
                pick = clips[i]
        if (pick === null && clips.length > 0)
            pick = clips[0]
        if (pick !== null)
            act("select", { clips: [String(pick.id)] })
    }
    property var exportColors: ({})
    property var exportCredits: ({ used: [], text: null })
    function uniqueExportPath(extension) {
        var stamp = Qt.formatDateTime(new Date(), "yyyyMMdd-HHmmss")
        return StandardPaths.writableLocation(StandardPaths.MoviesLocation) + "/" + fileStem() + "-" + stamp + "." + extension
    }
    function startPhoneExport(options, extension) {
        ownExport = act("start_export", Object.assign({ output: uniqueExportPath(extension) }, options)).ok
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
    // `proceed(discard)` is told whether the user chose to drop the unsaved edits.
    property var pendingReplace: null
    function guardedReplace(proceed) {
        if (!project.dirty) {
            proceed(false)
            return
        }
        pendingReplace = proceed
        discardDialog.open()
    }
    function finishReplace(discard) {
        var proceed = pendingReplace
        pendingReplace = null
        if (proceed)
            proceed(discard)
    }
    function saveFirst() {
        if (project.folder) {
            if (act("save_project", {}).ok)
                finishReplace(false)
            else
                pendingReplace = null
        } else {
            withFolder(function () { win.finishReplace(false) })
        }
    }
    function openProject(path) {
        if (path === project.folder) {
            page = "editor"
            if (project.recovery_pending > 0)
                recoveryDialog.open()
            return
        }
        guardedReplace(function (discard) {
            win.openEditorWith(act("open_project", { folder: path, discard: discard }))
        })
    }
    // "Open with Reframe" of the desktop, and files on the command line
    function openWhatWasGiven() {
        var given = JSON.parse(backend.openedWith(Qt.application.arguments.slice(1)))
        if (given.project)
            openProject(given.project)
        else if (given.photo)
            askWhatToMake({ photo: given.photo })
        else if (given.drawing)
            startDrawing(given.drawing)
        else if (given.files.length > 0)
            importPaths(given.files)
    }
    function askWhatToMake(given) {
        stillPurposes = named(act("still_purposes", {}).data, Language.shown)
        newProjectSheet.start(given)
    }
    // A photo is chosen first, and needs a folder to be copied to; the open project stays until all is there.
    property var photoWanted: null
    function startProject(wanted) {
        if (wanted.kind !== "photo") {
            guardedReplace(function (discard) { win.begin(wanted, { discard: discard }) })
        } else if (wanted.photo !== "") {
            startPhoto(wanted, wanted.photo)
        } else {
            photoWanted = wanted
            if (!backend.hasMediaPicker("photos") || !backend.pickMedia("photos"))
                photoDialog.open()
        }
    }
    function startPhoto(wanted, photo) {
        photoWanted = null
        guardedReplace(function (discard) {
            if (win.libraryFolder !== "") {
                win.begin(wanted, { discard: discard, photo: photo })
            } else {
                win.placeFor = function (folder) { win.begin(wanted, { discard: discard, photo: photo, folder: folder }) }
                win.askForFolder()
            }
        })
    }
    // An SVG file is a design of its size.
    function startDrawing(file) {
        startPhoto({ kind: "design", drawing: file, width: 0, height: 0, purpose: "", photo: "", words: "" }, "")
    }
    function begin(wanted, more) {
        var args = Object.assign({ kind: wanted.kind }, more)
        if (wanted.drawing) {
            delete args.photo
            args.drawing = wanted.drawing
        } else if (wanted.kind !== "photo")
            Object.assign(args, { width: wanted.width, height: wanted.height })
        if (wanted.purpose !== "")
            args.purpose = wanted.purpose
        var made = act("new_project", args)
        openEditorWith(made)
        if (!made.ok)
            return
        newProjectSheet.done()
        if (made.data)
            shell.toasts.show(qsTr("This photo has %1 × %2 pixels, more than a picture can have here. It is worked on and exported with %3 × %4; the file stays as it is.")
                              .arg(made.data.photo[0]).arg(made.data.photo[1]).arg(made.data.still[0]).arg(made.data.still[1]), "info")
        if (wanted.kind !== "video")
            shell.tool = "draw"
        // a file that was opened with the app, and is to be part of a video
        if (wanted.kind === "video" && wanted.photo !== "")
            importPaths([wanted.photo])
        if (wanted.words !== "")
            tellAgent(wanted.words)
    }
    // Closing the window asks about unsaved work and a running export.
    property bool closeConfirmed: false
    readonly property bool scripted: Qt.application.arguments.some(function (a) { return a.startsWith("--selftest") })
    // The window as it was, on a screen that is there, or as large as fits.
    function showInPlace() {
        if (scripted || Theme.touch) {
            show()
            return
        }
        var screens = Qt.application.screens.map(function (s) {
            return { x: s.virtualX, y: s.virtualY, width: Math.min(s.width, s.desktopAvailableWidth), height: Math.min(s.height, s.desktopAvailableHeight) }
        })
        var place = WindowPlace.restored(layoutSettings.place, screens, minimumWidth, minimumHeight) || WindowPlace.first(screens[0])
        width = place.width
        height = place.height
        if (place.x !== undefined) {
            x = place.x
            y = place.y
        }
        place.maximized ? showMaximized() : show()
    }
    function rememberPlace() {
        if (scripted || Theme.touch || visibility === Window.FullScreen || visibility === Window.Minimized)
            return
        var last = WindowPlace.parse(layoutSettings.place) || WindowPlace.preferred
        layoutSettings.place = JSON.stringify(visibility === Window.Maximized
                ? { x: last.x, y: last.y, width: last.width, height: last.height, maximized: true }
                : { x: x, y: y, width: width, height: height, maximized: false })
    }
    onClosing: close => {
        rememberPlace()
        if (closeConfirmed || scripted)
            return
        if (exportData.state === "running" && !leaveExportDialog.confirmed) {
            close.accepted = false
            leaveExportDialog.open()
            return
        }
        leaveExportDialog.confirmed = false // the user may stay after all, and export again
        if (project.dirty) {
            close.accepted = false
            guardedReplace(function (discard) {
                if (discard && !act("discard_changes", {}).ok)
                    return
                win.closeConfirmed = true
                win.close()
            })
        }
    }
    // A crashed session leaves its edits in the journal; editing waits until they are recovered or discarded.
    function openEditorWith(result) {
        if (!result || !result.ok)
            return
        page = "editor"
        if (project.recovery_pending > 0)
            recoveryDialog.open()
        var unavailable = result.data && result.data.unavailable ? result.data.unavailable : []
        var fonts = unavailable.filter(function (part) { return part.what === "font" })
                               .map(function (part) { return part.id })
                               .filter(function (name, i, all) { return all.indexOf(name) === i })
        if (fonts.length > 0)
            shell.toasts.show((fonts.length === 1 ? qsTr("Missing font: %1. Another one is shown until you import it")
                                                    : qsTr("Missing fonts: %1. Others are shown until you import them")).arg(fonts.join(", ")), "info")
        var pages = unavailable.filter(function (part) { return part.what === "page" })
        if (pages.length > 0)
            shell.toasts.show(qsTr("An HTML scene is not shown: %1").arg(pages[0].id), "info")
        var signs = unavailable.filter(function (part) { return part.what === "sign" })
                               .map(function (part) { return part.id })
                               .filter(function (sign, i, all) { return all.indexOf(sign) === i })
        if (signs.length > 0)
            shell.toasts.show(qsTr("No font for %1 in an HTML scene. Import one that has it").arg(signs.join(" ")), "info")
        var known = ["font", "page", "sign"]
        var skipped = unavailable.filter(function (part) { return known.indexOf(part.what) < 0 }).length
        if (skipped > 0)
            shell.toasts.show(skipped === 1 ? qsTr("1 effect or animation needs a newer Reframe. Kept in the project, left out of the picture")
                              : qsTr("%n effects or animations need a newer Reframe. Kept in the project, left out of the picture", "", skipped), "info")
    }
    readonly property var displayTimeline: {
        return {
            tracks: timelineData.tracks.map(function (track) {
                return Object.assign({}, track, {
                    id: String(track.id),
                    clips: track.clips.map(function (clip) {
                        return Object.assign({}, clip, {
                            id: String(clip.id), label: clip.name, on_main: track.kind === "main",
                            sourceOffset: clip.source_offset === null ? undefined : clip.source_offset,
                            sourceDuration: clip.source_duration === null ? undefined : clip.source_duration
                        })
                    })
                })
            }),
            markers: timelineData.markers.map(function (marker) {
                return Object.assign({}, marker, { id: String(marker.id), at: marker.time })
            })
        }
    }
    // An edit of timeline clips: of the named ones only while linked clips are edited alone.
    function edit(action, args) {
        return act(action, Object.assign({ alone: shell.timeline.alone }, args))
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
    // not text below: the scripted session of the self-test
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
        var actual = selectionData.clips.map(function (id) { return String(id) })
        if (actual.length !== selection.length || actual[0] !== selection[0])
            return e2eFail("selection did not survive layout changes")
    }
    function e2eDragOnStage(from, to) {
        var a = graphicStage.mapToItem(null, from.x, from.y), b = graphicStage.mapToItem(null, to.x, to.y)
        e2eDriver.mouse(2, a.x, a.y, 0, 0)
        e2eDriver.mouse(0, a.x, a.y, 1, 0)
        for (var step = 1; step <= 6; step++)
            e2eDriver.mouse(2, a.x + (b.x - a.x) * step / 6, a.y + (b.y - a.y) * step / 6, 1, 0)
        e2eDriver.mouse(1, b.x, b.y, 1, 0)
        e2eDriver.settle()
    }
    // Draws two shapes on the picture, groups, lines up and animates them by hand, and undoes it.
    // Anything but true when something went wrong.
    function e2ePicture() {
        // every tool opens without a word in the log
        var tool = shell.tool, workspaceTools = Object.keys(shell.toolSlots)
        for (var i = 0; i < workspaceTools.length; i++) {
            shell.tool = workspaceTools[i]
            e2eDriver.wait(100)
        }
        shell.tool = tool
        e2eDriver.settle()

        // the last picture stays until the next one is there
        var stage = shell.player.stageRect, near = shell.player.mapToItem(null, stage.x + stage.width * 0.1, stage.y + stage.height * 0.1)
        e2eAction("clear_selection", {})
        e2eDriver.wait(300)
        if (e2eDriver.pixel(near.x, near.y) % 0x1000000 === 0)
            return e2eFail("the picture is not shown")
        for (var step = 0; step < 40; step++) {
            var shown = backend.previewUrl
            e2eAction("step_frames", { frames: step < 20 ? 1 : -1 })
            for (var wait = 0; wait < 100 && backend.previewUrl === shown; wait++)
                e2eDriver.wait(1)
            if (e2eDriver.pixel(near.x, near.y) % 0x1000000 === 0)
                return e2eFail("the player is black between two pictures")
        }

        // one click on the picture selects what is there, a double click opens it
        var text = allClips().filter(function (clip) { return clip.kind === "text" })[0]
        e2eAction("seek", { time: String(text.start + 2 * TimelineMath.frame(project.fps_num, project.fps_den)) })
        e2eDriver.wait(300)
        var middle = shell.player.mapToItem(null, stage.x + stage.width / 2, stage.y + stage.height / 2)
        var click = function () {
            e2eDriver.mouse(2, middle.x, middle.y, 0, 0)
            e2eDriver.mouse(0, middle.x, middle.y, 1, 0)
            e2eDriver.mouse(1, middle.x, middle.y, 1, 0)
            e2eDriver.settle()
        }
        click()
        if (backend.playing || String(inspectorData.clip) !== String(text.id))
            return e2eFail("a click on the text did not select it")
        e2eDriver.mouse(3, middle.x, middle.y, 1, 0)
        e2eDriver.settle()
        if (graphic === null)
            return e2eFail("a double click did not open the text")
        e2eAction("close_graphic", {})
        e2eAction("undo", {})
        return true
    }
    function e2eGraphics() {
        var stage = graphicStage
        if (!stage)
            return e2eFail("there is no place to draw")
        e2eAction("seek", { time: "0" })
        var clips = project.clip_count
        var drag = e2eDragOnStage
        var at = function (x, y) {
            return Qt.point(stage.stageX(x * project.width), stage.stageY(y * project.height))
        }
        drawTool = "rectangle"
        drag(at(0.1, 0.1), at(0.35, 0.4))
        if (project.clip_count !== clips + 1 || graphic === null || graphic.layers.length !== 1)
            return e2eFail("drawing did not make an open graphic")
        drawTool = "ellipse"
        drag(at(0.55, 0.5), at(0.8, 0.8))
        if (graphic.layers.length !== 2 || drawTool !== "select")
            return e2eFail("the second shape was not drawn into the graphic")
        // by hand: one is dragged, and one undo takes the whole drag back
        var before = JSON.stringify(graphic.boxes)
        drag(at(0.67, 0.65), at(0.6, 0.55))
        var moved = JSON.stringify(graphic.boxes)
        if (moved === before)
            return e2eFail("dragging did not move the shape")
        stage.forceActiveFocus()
        e2eKey(Qt.Key_Z, Qt.ControlModifier, "z")
        if (JSON.stringify(graphic.boxes) !== before)
            return e2eFail("one undo did not take the drag back")
        e2eKey(Qt.Key_A, Qt.ControlModifier, "a")
        if (graphic.nodes.length !== 2)
            return e2eFail("not everything was selected")
        e2eAction("arrange_nodes", { how: "top" })
        if (Math.abs((graphic.boxes[0].y - graphic.boxes[0].height / 2) - (graphic.boxes[1].y - graphic.boxes[1].height / 2)) > 0.01)
            return e2eFail("the shapes were not lined up")
        e2eKey(Qt.Key_G, Qt.ControlModifier, "g")
        if (graphic.layers.length !== 3 || graphic.layers[0].kind !== "group" || graphic.nodes.length !== 1)
            return e2eFail("the shapes were not grouped")
        e2eAction("add_motion", { preset: "fade", slot: "in" })
        if (graphic.animations.length !== 1)
            return e2eFail("the group was not animated")
        e2eKey(Qt.Key_Z, Qt.ControlModifier, "z")
        if (graphic.animations.length !== 0)
            return e2eFail("undo did not remove the animation")
        e2eKey(Qt.Key_Z, Qt.ControlModifier | Qt.ShiftModifier, "z")
        // Esc: out of the selection, then out of the graphic
        e2eKey(Qt.Key_Escape, 0, "")
        e2eKey(Qt.Key_Escape, 0, "")
        if (graphic !== null)
            return e2eFail("Esc did not leave the graphic")
        e2eDriver.report("E2E graphics drawn, arranged and animated")
        return true
    }
    // Makes a thumbnail from the video with the dialog, moves its picture by hand in the player and comes
    // back to the video. Anything but true when something went wrong.
    function e2eStills() {
        var clips = project.clip_count
        openStills()
        e2eDriver.wait(300)
        if (!stillsDialog.opened || stillPurposes.length === 0)
            return e2eFail("the dialog for stills did not open")
        stillsDialog.make(playheadData.playhead)
        e2eDriver.wait(300)
        if (stillsDialog.opened || openStill === null || graphic === null || graphic.layers.length !== 1)
            return e2eFail("the still was not made and opened")
        e2eAction("select_nodes", { all: true })
        var box = graphic.boxes[0], stage = graphicStage
        if (Math.abs(box.x - openStill.width / 2) > 1 || Math.abs(box.y - openStill.height / 2) > 1)
            return e2eFail("the handles are not in the middle of the still")
        var x = openStill.width / 2, y = openStill.height * 0.6
        e2eDragOnStage(Qt.point(stage.stageX(x), stage.stageY(y)), Qt.point(stage.stageX(x), stage.stageY(y + openStill.height / 8)))
        if (graphic.boxes[0].y <= box.y || project.clip_count !== clips)
            return e2eFail("the picture of the still was not dragged")
        var still = openStill.id
        e2eAction("open_still", {})
        if (openStill !== null || graphic !== null)
            return e2eFail("the video did not come back")
        while (project.stills.length > 0 && historyData.can_undo)
            e2eAction("undo", {})
        if (project.stills.length !== 0 || project.clip_count !== clips)
            return e2eFail("undo did not take the still back")
        e2eDriver.report("E2E still made and edited by hand")
        return true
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
    // One project of each kind, from the dialog; the photo is a picture of this window.
    function e2eBegin() {
        askWhatToMake(null)
        e2eDriver.wait(300)
        newProjectSheet.accept()
        e2eDriver.wait(300)
        if (project.kind !== "video" || project.clip_count !== 0 || openStill !== null)
            return e2eFail("the dialog did not begin a video")
        askWhatToMake(null)
        newProjectSheet.kind = "design"
        newProjectSheet._purpose(0)
        newProjectSheet.accept()
        e2eDriver.wait(300)
        if (project.kind !== "design" || openStill === null || openStill.width !== newProjectSheet.sideWidth || !shell.canExport)
            return e2eFail("the dialog did not begin a design")
        if (!canHideTimeline || !shell.timelineHidden)
            return e2eFail("a design has a timeline nobody asked for")
        var look = shell.player.look, before = JSON.stringify([project.revision, project.stills])
        look.zoomTo(64)
        // A slow computer takes longer to draw the part.
        for (var waited = 0; waited < 25 && backend.previewUrl.indexOf("?part=") < 0; waited++)
            e2eDriver.wait(200)
        if (backend.previewUrl.indexOf("?part=") < 0 || JSON.stringify([project.revision, project.stills]) !== before)
            return e2eFail("looking closer did not show a part, or changed the project")
        // a rectangle of 2 by 2 pixels, drawn at 6400%
        drawTool = "rectangle"
        var side = Math.floor(openStill.width / 2), high = Math.floor(openStill.height / 2)
        e2eDragOnStage(Qt.point(graphicStage.stageX(side), graphicStage.stageY(high)), Qt.point(graphicStage.stageX(side + 2), graphicStage.stageY(high + 2)))
        var drawn = graphic.boxes[0]
        if (!drawn || Math.abs(drawn.width - 2) > 0.05 || Math.abs(drawn.x - side - 1) > 0.05)
            return e2eFail("what was drawn at 6400% is not where the pointer was: " + JSON.stringify(drawn))
        // one corner of it, after a double click
        var corner = Qt.point(graphicStage.stageX(side + 2), graphicStage.stageY(high + 2))
        e2eAction("open_points", {})
        e2eDragOnStage(corner, Qt.point(corner.x + look.scale, corner.y + look.scale))
        var dot = graphic.points ? graphic.points.dots[2] : null
        if (!dot || Math.abs(dot[0] - side - 3) > 0.1 || Math.abs(dot[1] - high - 3) > 0.1 || graphic.points.dots.length !== 4)
            return e2eFail("a point was not dragged by one pixel: " + JSON.stringify(dot))
        e2eAction("undo", {})
        canvasKey("canvas_fit")
        e2eAction("undo", {})
        var file = e2eArg("output") + ".photo.png", taken = false
        shell.grabToImage(function (result) { taken = result.saveToFile(file) })
        for (var i = 0; i < 50 && !taken; i++)
            e2eDriver.wait(100)
        if (!taken)
            return e2eFail("no picture of the window could be taken")
        askWhatToMake({ photo: file })
        newProjectSheet.accept()
        e2eDriver.wait(300)
        if (discardDialog.opened) // what was drawn and undone
            discardDialog.accept()
        if (placeFor !== null) {
            saveProjectDialog.close()
            projectPlaceDialog.close()
            placeFor = null
            begin({ kind: "photo", purpose: "", words: "", photo: file }, { photo: file, folder: e2eArg("project") + "-photo", discard: true })
        }
        e2eDriver.wait(300)
        if (project.kind !== "photo" || openStill === null || graphic === null || graphic.layers.length !== 1)
            return e2eFail("the dialog did not begin a photo")
        e2eDriver.report("E2E a video, a design and a photo were begun")
        return true
    }
    function startAgentSession() {
        var made = Qt.createComponent("TestAgentSession.qml")
        var session = made.createObject(win, { win: win, shell: shell, store: chatStore })
        try {
            session.run()
            Qt.exit(0)
        } catch (error) {
            console.error(error)
            Qt.exit(1)
        }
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
        if (libraryFolder === "")
            e2eAction("save_project_as", { folder: folder })
        else if (!project.folder || !project.folder.startsWith(libraryFolder))
            return e2eFail("a new project got no folder in the library: " + project.folder)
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
            e2eDropTick = Math.round((dropX / zoomData.pps * TimelineMath.tps) / frame) * frame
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
            e2eAction("run_teleprompter", { play: true, lines: 1000 })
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
            if (e2ePicture() !== true)
                return
            if (e2eGraphics() !== true)
                return
            if (e2eStills() !== true)
                return
            var exportArgs = { output: e2eArg("output") }
            if (e2eArg("preset") !== "")
                exportArgs.preset = e2eArg("preset")
            e2eAction("start_export", exportArgs)
            e2eStage = 4
            e2eWait = 0
            e2eTimer.start()
        } else if (e2eStage === 4 && exportData.state === "finished") {
            if (!(teleprompterLive.position_lines > 0))
                return e2eFail("the teleprompter did not scroll by itself")
            e2eReplaceGuard()
            page = "home"
            e2eDriver.wait(300)
            if (shell.visible)
                return e2eFail("the editor is still there behind the start page")
            page = "editor"
            e2eDriver.wait(300)
            if (!shell.visible || home.visible)
                return e2eFail("the editor did not come back from the start page")
            e2eAction("save_project", {})
            e2eTimer.stop()
            if (e2eBegin() !== true)
                return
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
    // text again
    Timer {
        id: e2eTimer
        interval: 50
        repeat: true
        onTriggered: win.advanceE2e()
    }
    Component.onCompleted: {
        Colors.used = function () { return act("used_colors", {}).data.colors || [] }
        showInPlace()
        // the scripted session gets its own config directory, so rebinding keys in the test
        // never touches the real user settings
        LayoutStore.fromJson(layoutSettings.panes)
        var e2eConfig = e2eArg("config")
        backend.setConfigDir(e2eConfig !== "" ? e2eConfig
                : StandardPaths.writableLocation(StandardPaths.AppConfigLocation))
        if (libraryFolder !== "")
            act("set_project_library", { folder: libraryFolder })
        win.includedData = JSON.parse(backend.invoke("bundled_assets", "{}")).data
        win.licencesData = JSON.parse(backend.invoke("licences", "{}")).data
        if (Qt.application.arguments.indexOf("--selftest") >= 0) {
            Qt.callLater(Qt.quit)
        } else if (Qt.application.arguments.indexOf("--selftest-e2e") >= 0) {
            Qt.callLater(startE2e)
        } else if (Qt.application.arguments.indexOf("--selftest-agent") >= 0) {
            Qt.callLater(startAgentSession)
        } else {
            updater.setConfigDir(StandardPaths.writableLocation(StandardPaths.AppConfigLocation))
            if (Qt.platform.os === "linux")  // elsewhere the system remembers the last folder
                importDialog.currentFolder = saveProjectDialog.currentFolder = openProjectDialog.currentFolder = saveFolder
            if (!Theme.touch)
                Qt.callLater(openWhatWasGiven)
            if (LayoutClass.touchPrimary || LayoutClass.phone)
                page = "home"
        }
    }
    Connections {  // a phone ends suspended apps without asking, so going to the background saves
        target: Qt.application
        function onStateChanged() {
            if (win.libraryFolder !== "" && Qt.application.state !== Qt.ApplicationActive
                    && Qt.application.state !== Qt.ApplicationInactive
                    && project.folder && project.dirty && project.recovery_pending === 0)
                act("save_project", {})
        }
    }
    Connections {
        target: shell.toasts
        function onActionTriggered(id, index) {
            if (id === win.updateToast)
                updateDialog.open()
            else if (win.exportedFiles[id])
                Qt.openUrlExternally(win.fileUrl(index === 0 ? win.exportedFiles[id].replace(/[\\/][^\\/]*$/, "") : win.exportedFiles[id]))
        }
    }
    Connections {
        target: backend
        function onMessageChanged() {
            if (backend.message !== "")
                shell.toasts.show(Format.told(backend.message), "error")
        }
        function onChatChanged() { chatStore.apply(backend.chat) }
        function onTimelineChanged() {
            timelineStore.apply(backend.timeline)
            shell.timeline.snapping = timelineData.snapping
        }
        function onSelectionChanged() {
            shell.timeline.selection = selectionData.clips.map(function (id) { return String(id) })
        }
        function onZoomChanged() {
            shell.timeline.pixelsPerSecond = zoomData.pps
        }
    }

    EditorShell {
        id: shell
        designing: win.openStill !== null
        anchors.fill: parent
        // behind the start page it would still be there for a screen reader
        visible: !(home.visible && home.opacity === 1)
        toastParent: home.visible ? home : shell
        recentProjects: recentData
        currentProjectFolder: win.projectFolder
        anchors.topMargin: win.titleStrip
        projectName: project.name
        unsaved: project.dirty
        canvasSummary: qsTr("%1 × %2 · %3 fps").arg(project.width).arg(project.height).arg(Math.round(project.fps))
        aspect: win.shownCanvas.width / win.shownCanvas.height
        fpsNum: project.fps_num
        fpsDen: project.fps_den
        duration: timelineData.duration
        // the clock's own property: the timeline snapshot is not republished while playing
        playhead: playheadData.playhead
        playing: backend.playing
        pixelsPerSecond: zoomData.pps
        snapping: timelineData.snapping
        tracks: displayTimeline.tracks
        captions: timelineData.captions
        selection: selectionData.clips.map(function (id) { return String(id) })
        markers: displayTimeline.markers
        canExport: project.clip_count > 0 || project.stills.length > 0
        exportStatus: exportData
        onExportCancelRequested: act("cancel_export", {})
        updatesSupported: updateData.supported
        waitingEdits: project.recovery_pending
        onRecoverRequested: win.recoverEdits()
        onRecoveryDiscardRequested: discardRecoveryDialog.open()
        stageEmpty: project.clip_count === 0 && win.openStill === null
        hasMedia: assetData.assets.some(function (a) { return ["video", "image", "audio"].indexOf(a.kind) >= 0 })
        keySequences: shortcutData.bindings
        shortcutGroups: shortcutData.groups
        shortcutConflictWarning: win.shortcutConflictWarning
        canUndo: historyData.can_undo
        canRedo: historyData.can_redo
        mediaSlot: mediaPanel
        workspace: win.workspace
        chatSlot: chatPanel
        markedClips: win.agentStatus.changed.map(String)
        onWorkspacePicked: id => win.pickWorkspace(id)
        onAgentSettingsRequested: agentSettingsDialog.open()
        onModelSettingsRequested: modelSettingsDialog.open()
        onCheckRequested: win.checkEdit()
        onNotesRequested: notesDialog.open()
        onStillsRequested: win.openStills()
        onRangeActionRequested: (action, from, to) => {
            if (action === "ask") {
                win.askAbout(qsTr("From %1 to %2:").arg(Format.timecode(from, project.fps_num, project.fps_den)).arg(Format.timecode(to, project.fps_num, project.fps_den)))
            } else {
                act("pause", {})
                noteDialog.area = null
                noteDialog.span = { from: String(from), to: String(to) }
                noteDialog.open()
            }
        }
        onLanguageRequested: languageDialog.open()
        detailsSlot: inspectorPanel
        still: win.openStill !== null
        pictureSize: win.openStill !== null ? Qt.size(win.openStill.width, win.openStill.height) : Qt.size(0, 0)
        timelineHidden: win.canHideTimeline && !win.timelineShown
        canvasBar: Component {
            Column {
                spacing: Theme.space1
                PictureStrip {
                    visible: project.kind !== "video" || project.stills.length > 1
                    width: parent.width
                    stills: project.stills
                    open: win.openStill !== null ? win.openStill.id : 0
                    revision: project.revision
                    onPicked: id => act("open_still", { still: id })
                    onAdded: win.openMade(act("add_still", { width: win.openStill.width, height: win.openStill.height }))
                    onCopied: id => win.openMade(act("copy_still", { still: id }))
                    onRenamed: (id, name) => act("set_still", { still: id, name: name })
                    onMoved: (id, index) => act("set_still", { still: id, index: index })
                    onExportRequested: id => win.askForPictures(id, false)
                    onVideoRequested: id => win.useInVideo(id)
                    onRemoved: id => win.removePicture(id)
                }
                CanvasBar {
                    width: parent.width
                    look: shell.player.look
                    canUndo: historyData.can_undo
                    canRedo: historyData.can_redo
                    rulers: layoutSettings.rulers
                    grid: layoutSettings.grid
                    hasSelection: win.graphic !== null && win.graphic.around !== null
                    canHide: win.canHideTimeline
                    timeline: win.timelineShown
                    onUndoRequested: act("undo", {})
                    onRedoRequested: act("redo", {})
                    onSelectionRequested: win.lookAtSelection()
                    onRulersToggled: on => layoutSettings.rulers = on
                    onGridPicked: size => layoutSettings.grid = size
                    onTimelineToggled: on => win.timelineShown = on
                }
            }
        }
        stageTaken: win.graphic !== null || win.cropping
        barsSlot: win.graphic !== null && win.openStill === null ? motionBars : null // a still does not move
        stageSlot: Component {
            Item {
                id: stageContent
                readonly property var canvas: win.shownCanvas
                readonly property real canvasScale: canvas.width > 0 && canvas.height > 0
                                                    ? Math.min(width / canvas.width, height / canvas.height) : 1
                readonly property real canvasOriginX: (width - canvas.width * canvasScale) / 2
                readonly property real canvasOriginY: (height - canvas.height * canvasScale) / 2
                readonly property var geometry: inspectorData.stage
                // handles only while editing, on a clip the picture shows
                readonly property bool handles: !shell.fullscreen && !backend.playing && !win.pointing
                                                && inspectorData.playhead_in_clip !== null
                                                // at its end the picture is already the next clip's
                                                && (inspectorData.playhead_in_clip < inspectorData.duration || playheadData.playhead >= project.duration)
                // a new mask is as large as the picture, so only one of the two has handles at a time
                readonly property bool masking: handles && shell.tool === "mask" && (!Theme.phone || shell.toolPanel.opened)
                                                && !!geometry && !!geometry.mask && !!inspectorData.mask && !win.cropping
                Connections {
                    target: shell.player
                    // a handle is not the picture under it
                    function taken(x, y) {
                        return stageContent.masking || (transformOverlay.visible && transformOverlay.onHandle(x * stageContent.width, y * stageContent.height))
                    }
                    function onPictureTapped(x, y) {
                        if (!taken(x, y))
                            act("select_under", { x: x * stageContent.canvas.width, y: y * stageContent.canvas.height })
                    }
                    function onPictureOpened(x, y) {
                        if (taken(x, y))
                            return
                        if (win.canOpenGraphic)
                            win.openGraphic()
                        else if (inspectorData.kind === "page")
                            win.typeInPage(x * stageContent.canvas.width, y * stageContent.canvas.height)
                    }
                }
                Image {
                    objectName: "preview"
                    // Of a still only the part that can be seen is there. It stays where it belongs in the
                    // picture until the next one has come.
                    property var part: null
                    readonly property bool whole: part === null || win.openStill === null
                    x: whole ? 0 : part[0] * stageContent.canvasScale
                    y: whole ? 0 : part[1] * stageContent.canvasScale
                    width: whole ? parent.width : part[2] * stageContent.canvasScale
                    height: whole ? parent.height : part[3] * stageContent.canvasScale
                    onStatusChanged: if (status === Image.Ready) {
                        var given = String(source).split("?part=")[1]
                        part = given ? given.split(",").map(Number) : null
                    }
                    source: backend.previewUrl
                    fillMode: whole ? Image.PreserveAspectFit : Image.Stretch
                    cache: false
                    asynchronous: true
                    retainWhileLoading: true // without it there is no picture until the next one is there
                }
                Repeater { // what an app covers of a still
                    model: stillBar.covered && win.openStill ? win.openStill.covered : []
                    Rectangle {
                        required property var modelData
                        readonly property real wide: stageContent.canvas.width * stageContent.canvasScale
                        readonly property real high: stageContent.canvas.height * stageContent.canvasScale
                        x: stageContent.canvasOriginX + modelData.x * wide
                        y: stageContent.canvasOriginY + modelData.y * high
                        width: modelData.width * wide
                        height: modelData.height * high
                        color: Theme.scrim
                        border.width: Theme.borderWidth
                        border.color: Theme.safeArea
                        Txt { anchors.centerIn: parent; width: Math.min(implicitWidth, parent.width); text: modelData.by; small: true }
                    }
                }
                PicturePicker {
                    anchors.fill: parent
                    z: 40
                    visible: win.pointing
                    pixel: stageContent.canvasScale
                    colorsAt: (x, y) => {
                        var result = act("colors_around", { x: x, y: y, reach: 4 })
                        return result.ok ? result.data.colors : []
                    }
                    onCanceled: {
                        Colors.cancel()
                        if (win.pickingColor) {
                            win.pickingColor = false
                            act("start_color_pick", { on: false })
                        }
                    }
                    onPicked: (x, y) => {
                        var chroma = win.pickingColor
                        win.pickingColor = false
                        var result = act("pick_color", { x: x, y: y })
                        if (Colors.asking)
                            result.ok ? Colors.give(result.data.color) : Colors.cancel()
                        else if (result.ok && chroma)
                            act("set_property", { path: "chroma.color", value: result.data.color })
                    }
                }
                StillBar {
                    id: stillBar
                    x: shell.player.stageBounds.x - shell.player.stageRect.x
                    y: shell.player.stageBounds.y - shell.player.stageRect.y + (canvasRulers.visible ? canvasRulers.thick : 0)
                    width: shell.player.stageBounds.width
                    height: shell.player.stageBounds.height - (canvasRulers.visible ? canvasRulers.thick : 0)
                    z: 30
                    visible: win.openStill !== null
                    still: win.openStill
                    closable: !win.canHideTimeline
                    revision: project.revision
                    onLanguagePicked: language => act("open_still", { still: win.openStill.id, language: language })
                    onWordsRequested: stillWords.open()
                    onClosed: act("open_still", {})
                }
                Badge {
                    visible: win.hdrProject && !backend.playing && !shell.fullscreen
                    text: win.markingHighlights ? qsTr("Stripes: brighter than white") : qsTr("HDR shown in normal colours")
                    x: Theme.space2
                    y: Theme.space2
                }
                // What lies on the picture may reach into the black around it, and no further.
                Item {
                    x: shell.player.stageBounds.x - shell.player.stageRect.x
                    y: shell.player.stageBounds.y - shell.player.stageRect.y
                    width: shell.player.stageBounds.width
                    height: shell.player.stageBounds.height
                    clip: true
                    Item {
                        x: -parent.x
                        y: -parent.y
                        width: stageContent.width
                        height: stageContent.height
                        CanvasRulers {
                            id: canvasRulers
                            visible: win.openStill !== null && !shell.fullscreen
                            x: -parent.x
                            y: -parent.y
                            z: 1 // guides can be taken from over the picture
                            width: parent.parent.width
                            height: parent.parent.height
                            look: shell.player.look
                            rulers: layoutSettings.rulers && !Theme.phone
                            grid: layoutSettings.grid
                            guides: win.openStill !== null && layoutSettings.rulers ? win.openStill.guides : ({ x: [], y: [] })
                            movable: win.drawTool === "select"
                            onGuidesEdited: guides => act("set_still", { still: win.openStill.id, guides: guides })
                        }
                        GraphicOverlay {
                            id: graphicOverlay
                            grid: win.openStill !== null ? layoutSettings.grid : 0
                            visible: (win.graphic !== null || win.drawTool !== "select") && !win.pinning && !shell.fullscreen && !backend.playing && !win.pointing
                            anchors.fill: parent
                            graphic: win.graphic
                            run: (action, args) => action === "arrange_nodes" ? win.arrange(args.how) : act(action, args)
                            canvasScale: stageContent.canvasScale
                            originX: stageContent.canvasOriginX
                            originY: stageContent.canvasOriginY
                            tool: win.drawTool
                            picture: win.drawPicture
                            menu: win.arrangeMenu
                            showPivot: win.showPivot
                            cropRatio: win.cropRatio
                            photoPart: win.photoPart
                            levelling: win.levelling
                            onLevelled: win.levelling = false
                            brushLook: win.brushLook
                            pickAway: win.pickAway
                            takingFrom: win.takingFrom
                            marking: win.marking
                            extend: win.extend
                            onExtendPicked: sides => win.extend = sides
                            onBrushLookPicked: look => win.brushLook = look
                            onTaken: win.takingFrom = false
                            gradient: win.gradientPath !== "" && win.graphic !== null
                                      ? (win.graphic.gradients || []).filter(function (own) { return own.path === win.gradientPath })[0] || null : null
                            onToolDone: win.drawTool = "select"
                            onMenuPicked: entry => win.arrange(entry.how)
                            Component.onCompleted: win.graphicStage = graphicOverlay
                        }
                        TransformOverlay {
                            visible: stageContent.handles && !stageContent.masking && !!geometry && !!geometry.clip && !graphicOverlay.visible
                                     && inspectorData.kind !== "audio"
                            id: transformOverlay
                            mode: win.cropping ? "crop" : "transform"
                            bounds: Qt.rect(parent.parent.x, parent.parent.y, parent.parent.width, parent.parent.height)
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
                            visible: stageContent.masking
                            reference: stageContent
                            shape: inspectorData.mask && inspectorData.mask.shape === "rectangle" ? "rect" :
                                   (inspectorData.mask ? inspectorData.mask.shape : "rect")
                            inverted: inspectorData.mask ? inspectorData.mask.invert : false
                            feather: Number(inspectorValue("mask.feather", 0))
                            roundness: inspectorData.mask ? inspectorData.mask.roundness : 0
                            starPoints: inspectorData.mask ? inspectorData.mask.points : 5
                            starInner: inspectorData.mask ? inspectorData.mask.inner_ratio : 0.5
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
            brand: brandPanel,
            color: colorPanel,
            library: libraryPanel,
            generate: generatePanel,
            stickers: stickerPanel,
            draw: drawPanel,
            templates: templatePanel,
            charts: chartPanel,
            pages: pagePanel,
            adjust: inspectorPanel,
            speed: inspectorPanel,
            volume: inspectorPanel,
            smart: smartPanel
        })
        Component.onCompleted: player.canvasKey.connect(win.canvasKey)
        onPlayToggled: playing => {
            if (!playing || timelineData.duration > 0)
                act(playing ? "play" : "pause", {})
        }
        onStepFramesRequested: frames => act("step_frames", { frames: frames })
        onSeekRequested: ticks => act("seek", { time: String(ticks) })
        onUndoRequested: act("undo", {})
        onRedoRequested: act("redo", {})
        onExportRequested: {
            if (project.clip_count === 0 && project.stills.length > 0)
                win.askForPictures(win.openStill !== null ? win.openStill.id : 0, win.openStill === null)
            else if (project.clip_count === 0)
                shell.toasts.show(qsTr("Add something to the timeline before exporting"), "info")
            else if (exportData.state === "running" && !Theme.touch)
                shell.toasts.show(qsTr("An export is already running"), "info")
            else {
                // asked now and not at the start: it opens every encoder once
                win.exportColors = act("export_colors", {}).data
                win.exportCredits = act("credits", {}).data
                Theme.touch ? exportSheet.open() : exportOptionsDialog.open()
            }
        }
        magnet: project.magnet
        previewScale: timelineData.preview_scale
        player.looping: playheadData.loop_enabled
        player.load: playheadData.load
        player.soundPending: playheadData.sound_pending
        player.offerCopies: win.tooHeavy
        player.onCopiesRequested: {
            win.tooHeavy = false
            // They are used in the player once they are there.
            act("generate_proxies", {})
        }
        player.onCopiesDeclined: win.tooHeavy = false
        player.cropping: win.cropping
        player.canCrop: win.canCrop
        player.picking: win.pointing
        player.pinning: win.pinning
        player.pins: win.pinsNow
        player.onPinningToggled: on => win.placeNote(on)
        player.onAreaPicked: area => {
            win.pinning = false
            noteDialog.area = area
            noteDialog.span = null
            noteDialog.open()
        }
        player.onPinPicked: notesDialog.open()
        player.onLoopToggled: on => act("set_loop", { enabled: on })
        player.onCropToggled: on => win.cropping = on && win.canCrop
        onFullscreenToggled: on => win.setFullscreen(on)
        onMagnetToggled: on => act("set_magnet", { on: on })
        onPreviewScalePicked: scale => act("set_preview_scale", { scale: scale })
        onTrackAddRequested: kind => act("add_track", { kind: kind })
        onMarkerActionRequested: (action, marker) => action === "remove"
                ? act("remove_marker", { marker: marker })
                : action === "follow"
                ? act("set_follow", { marker: marker, on: !timelineData.markers.some(function (m) { return String(m.id) === marker && m.follow === true }) })
                : act("move_marker", { marker: marker, time: String(playheadData.playhead) })
        onClipActionRequested: action => {
            if (action === "freeze") act("freeze_frame", {})
            else if (action === "extract_audio") act("extract_audio", {})
            else if (action === "save_vector") {
                saveVectorDialog.clip = selectionData.clips[0]
                saveVectorDialog.open()
            }
            else if (action === "page_to_layers") win.pageToLayers(selectionData.clips[0])
            else if (action === "save_page") savePageDialog.save(selectionData.clips[0])
            else if (action === "reverse") act("reverse", { on: !(shell.selectedClip && shell.selectedClip.reversed) })
            else if (action === "follow_motion") act("follow_motion", {})
            else if (action === "ask_agent") win.askAbout(win.selectedNames())
            else if (action === "group") act("group_clips", {})
            else if (action === "ungroup") act("ungroup_clip", {})
            else if (action === "ripple_delete") edit("delete_clips", { ripple: true })
            else if (action === "set_follow") act("set_follow", { on: !(shell.selectedClip && shell.selectedClip.follow === true) })
            else act(action, {})
        }
        onImportRequested: win.requestImport()
        onAddMediaRequested: {
            var media = assetData.assets.filter(function (a) { return ["video", "image", "audio"].indexOf(a.kind) >= 0 })
            var chosen = media.filter(function (a) { return String(a.id) === win.mediaSelection })
            if (media.length > 0)
                act("add_to_timeline", { asset: String((chosen[0] || media[0]).id) })
            else
                win.requestImport()
        }
        onRenameRequested: name => act("rename_project", { name: name })
        onNewRequested: win.askWhatToMake(null)
        onDuplicateRequested: edit("duplicate_clips", {})
        onBackRequested: win.page = "home"
        onShortcutRebindRequested: (action, keys) => win.rebindShortcut(action, keys)
        onShortcutsResetRequested: resetShortcutsDialog.open()
        onToolPicked: id => {
            if (win.pickingColor) {
                win.pickingColor = false
                act("start_color_pick", { on: false })
            }
            if (["adjust", "speed", "volume", "color", "filters", "effects", "transitions",
                 "animations", "mask", "chroma"].indexOf(id) >= 0)
                win.ensureClipSelected()
        }
        onCaptionRequested: (id, clip, lane, start) => {
            win.captionLane = lane
            win.captionOpened = String(id) + ":" + clip
            act("seek", { time: String(start) })
        }
        onCaptionTimesEdited: (id, clip, start, end) => win.moveCue(id, clip, start, end)
        onOpenRequested: openProjectDialog.open()
        onRecentOpenedRequested: path => win.openProject(path)
        onRecentsCleared: paths => paths.forEach(function (path) { act("forget_recent", { folder: path }) })
        onUpdatesRequested: updateDialog.open()
        onLicencesRequested: licencesDialog.open()
        onTimelineExportRequested: withFolder(function () {
            timelineExportOptions.open()
        })
        onSaveRequested: win.save()
        onSaveAsRequested: win.saveAs()
        timeline.onSelectionEdited: ids => act("select", { clips: ids, mode: "replace" })
        timeline.onSeekRequested: ticks => act("seek", { time: String(ticks) })
        timeline.onClipMoved: (clip, fromTrack, toTrack, start) =>
            edit("move_clip", { clip: clip, track: toTrack, start: String(start), snap: timeline.snapping })
        timeline.onClipTrimmed: (clip, edge, start, duration) => {
            var old = TimelineMath.find(timeline.tracks, clip).clip
            var delta = edge === "start" ? start - old.start : start + duration - old.start - old.duration
            edit("trim_clip", { clip: clip, edge: edge === "start" ? "head" : "tail",
                               delta: String(delta), snap: timeline.snapping })
        }
        timeline.onClipsMoved: (clips, delta) => edit("move_clips", { clips: clips, delta: String(delta) })
        timeline.onClipsSplit: (clips, at) => {
            act("seek", { time: String(at) })
            edit("split_at_playhead", { clips: clips })
        }
        // other clips stay where they are; the magnet closes the main track's gap by itself
        timeline.onDeleteRequested: ids => edit("delete_clips", { clips: ids, ripple: false })
        timeline.onTrackReordered: (track, step) => {
            var entry = timelineData.tracks.filter(function (t) { return String(t.id) === track })[0]
            if (entry)
                act("reorder_track", { track: track, index: entry.index + step })
        }
        timeline.onTrackRemoveRequested: track => act("remove_track", { track: track })
        timeline.onTrackSwitched: (track, prop, value) =>
            act("set_track_switch", { track: track, switch: prop, on: value })
        timeline.onMarkerRequested: at => act("add_marker", { time: String(at) })
        timeline.onSnappingChanged: act("set_snapping", { on: timeline.snapping })
        timeline.onPixelsPerSecondChanged: act("set_zoom", { pps: timeline.pixelsPerSecond })
    }

    Component {
        id: chatPanel
        ChatView {
            store: chatStore
            status: win.agentStatus
            settings: win.agentSettings
            run: win.agent
            projectEmpty: assetData.assets.length === 0
            onMediaRequested: win.requestImport()
            onSkillsRequested: skillsDialog.open()
            onSetupRequested: agentSettingsDialog.open()
            canDictate: win.canRecord
            dictation: JSON.parse(backend.dictation)
            onDictationToggled: on => act(on ? "start_dictation" : "stop_dictation", {})
            onDictationTaken: Qt.callLater(function () { act("close_dictation", {}) })
            onChangesRequested: turn => win.showChanges(turn)
            onCheckRequested: win.checkEdit()
            onLinkRequested: address => win.openLink(address)
            onFileOpened: path => Qt.openUrlExternally(win.fileUrl(path))
            onHelperRequested: name => helperDialog.read(name)
            onVersionsRequested: ask => {
                versionsDialog.ask = ask
                versionsDialog.open()
            }
            onBriefRequested: briefDialog.open()
        }
    }
    BriefDialog {
        id: briefDialog
        brief: win.project.brief || ({})
        notes: win.agentSettings.notes || []
        presets: win.registriesData.aspect_presets
        media: win.assetData.assets
        edit: win.edit
        run: win.agent
    }
    VersionsDialog {
        id: versionsDialog
        offer: win.agentStatus.offer || null
        aspect: project.width > 0 && project.height > 0 ? project.width / project.height : 1
        run: win.agent
    }
    StillsDialog {
        id: stillsDialog
        stills: win.project.stills || []
        moments: win.project.still_moments || ({ state: "idle" })
        purposes: win.stillPurposes
        playhead: win.playheadData.playhead
        hasVideo: win.project.clip_count > 0 && win.playheadData.playhead < win.project.duration
        revision: win.project.revision
        edit: win.act
        onStillPicked: still => win.act("open_still", { still: still })
        cameraData: win.cameraData
        onCameraDataPicked: what => win.cameraData = what
        onExportRequested: stills => win.exportStills(stills)
    }
    PictureExportDialog {
        id: pictureExport
        stills: win.project.stills || []
        layers: win.graphic !== null ? win.graphic.nodes : []
        cameraData: win.cameraData
        onCameraDataPicked: what => win.cameraData = what
        onWanted: args => win.exportStills(args)
        onCopyRequested: (format, scale) => win.copyAs(format, scale)
    }
    StillWordsDialog {
        id: stillWords
        still: win.openStill
        edit: win.act
    }
    Modal {
        id: stillProblems
        title: qsTr("Nothing was written")
        // only words that do not fit and old files can be passed over; the rules of a store cannot
        acceptText: qsTr("Write them anyway")
        rejectText: qsTr("Close")
        onAccepted: win.startStillExport({ anyway: true, replace: true })
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            text: (win.exportData.error || "").replace(/^Nothing was written.\n/, "").split("\n").map(Format.told).join("\n") + "\n\n"
                  + qsTr("Words that do not fit and files that are there already can be passed over. The rules of a store cannot.")
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    FolderDialog {
        id: stillFolderDialog
        title: qsTr("Choose a folder for the pictures")
        acceptLabel: qsTr("Export here")
        onAccepted: win.startStillExport({ folder: selectedFolder.toString() })
        onRejected: win.stillExport = null
    }
    HelperDialog {
        id: helperDialog
        busy: win.agentStatus.helpers !== undefined && win.agentStatus.helpers.indexOf(helper) >= 0
        run: win.agent
    }
    SkillsDialog {
        id: skillsDialog
        skills: win.agentSettings.skills
        problem: win.agentSettings.skill_problem
        canDraft: win.agentStatus.ready === "ready" && !win.agentStatus.working && chatStore.rows.count > 0
        keepsNew: win.agentSettings.skill_updates === true
        run: win.agent
    }
    VectorDialog {
        id: vectorDialog
        run: function (action, args) {
            var result = win.act(action, args)
            if (!result.ok)
                shell.toasts.show(qsTr("%1 was not imported: %2").arg(args.path.replace(/^.*[\\/]/, "")).arg(Format.told(result.error)), "error")
            return result
        }
    }
    FileDialog {
        id: saveVectorDialog
        property var clip: 0
        title: qsTr("Save as SVG")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "svg"
        nameFilters: [qsTr("SVG (*.svg)")]
        onAccepted: {
            var result = win.act("save_vector", { clip: clip, path: selectedFile.toString() })
            if (result.ok)
                shell.toasts.show(result.data.notes.length > 0 ? qsTr("Saved. %1").arg(result.data.notes.map(Format.told).join(" ")) : qsTr("Saved"), "info")
        }
    }
    FileDialog {
        id: savePageDialog
        property var clip: 0
        function save(page) {
            clip = page
            open()
        }
        title: qsTr("Save as HTML")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "html"
        nameFilters: [qsTr("HTML (*.html)")]
        onAccepted: {
            var result = win.act("save_page", { clip: clip, path: selectedFile.toString() })
            if (result.ok)
                shell.toasts.show(result.data.notes.length > 0 ? qsTr("Saved. %1").arg(result.data.notes.map(Format.told).join(" ")) : qsTr("Saved"), "info")
        }
    }
    FileDialog {
        id: openPageDialog
        title: qsTr("Open an HTML file")
        fileMode: FileDialog.OpenFiles
        nameFilters: [qsTr("HTML and ZIP files (%1)").arg(["html", "htm", "zip"].map(function (e) { return "*." + e }).join(" ")), qsTr("All files (*)")]
        onAccepted: win.importPaths(selectedFiles.map(function (file) { return file.toString() }))
    }
    // Opens the field of the words at a place of the picture.
    property string wordsWanted: ""
    function typeInPage(x, y) {
        var found = act("page_words_at", { x: x, y: y })
        if (!found.ok || !found.data.name)
            return
        wordsWanted = found.data.name
        shell.tool = "pages"
        if (Theme.phone && !shell.toolPanel.opened)
            shell.toolPanel.open()
    }
    function pageToLayers(clip) {
        var made = act("page_to_layers", { clip: clip })
        if (made.ok && made.data.notes.length > 0) {
            lost.lines = made.data.notes
            lost.open()
        }
    }
    function pastePage() {
        var text = Clipboard.page()
        if (text === "")
            return shell.toasts.show(qsTr("There is no HTML page on the clipboard"), "info")
        var paste = function () {
            var made = act("paste_page", { text: text })
            if (made.ok && made.data.notes.length > 0) {
                lost.lines = made.data.notes
                lost.open()
            }
        }
        // Only pictures need a place.
        text.indexOf("data:image/") >= 0 ? withFolder(paste) : paste()
    }
    FlatDialog {
        id: flatDialog
        onConfirmed: (lines, shapes) => act("start_smart", { tool: "take_apart", lines: lines, shapes: shapes })
    }
    CheckDialog {
        id: checkDialog
        check: JSON.parse(backend.check)
        revision: project.revision
        fpsNum: project.fps_num
        fpsDen: project.fps_den
        onStartRequested: act("check_edit", {})
        onPlacePicked: finding => {
            close()
            if (win.workspace === "chat" && Theme.phone)
                win.pickWorkspace("edit")
            if (design) {
                if (finding.nodes.length > 0 && (win.graphic !== null || act("open_graphic", {}).ok)) {
                    shell.tool = "draw"
                    act("select_nodes", { nodes: finding.nodes })
                }
                return
            }
            act("seek", { time: String(finding.from) })
            if (finding.clips.length > 0)
                act("select", { clips: finding.clips.map(String), mode: "replace" })
        }
        // Nobody waits for it any more.
        onClosed: if (check.state === "running") act("close_check", {})
    }
    ModelOffer {
        id: modelOffer
        property var wanted: null
        onAccepted: {
            if (!win.act("download_models", { models: offer.models, bytes: offer.bytes, hosts: offer.hosts }).ok)
                return
            win.waitsForModels = wanted
            modelSettingsDialog.open()
        }
    }
    ModelSettings {
        id: modelSettingsDialog
        models: win.onDeviceModels
        act: win.act
        onLinkRequested: address => win.openLink(address)
    }
    GenerateSettings {
        id: generateSettingsDialog
        making: win.making
        models: win.onDeviceModels
        run: win.agent
        act: win.act
        hasProject: !!project.folder
        onLinkRequested: address => win.openLink(address)
    }
    Modal {
        id: tidyDialog
        property int count: 0
        property real bytes: 0
        title: qsTr("Delete %n generated picture(s)?", "", count)
        acceptText: qsTr("Delete")
        destructive: true
        onAccepted: act("delete_unused_results", {})
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            text: qsTr("Nothing in the project uses them. Their files, %1, are deleted for good. Pictures that others were made from stay.").arg(Format.megabytes(tidyDialog.bytes))
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    SendDialog {
        id: sendDialog
        readonly property var asking: win.making.jobs.filter(function (job) { return job.state === "asking" })[0] || null
        onAskingChanged: next()
        onClosed: Qt.callLater(next) // several can wait
        function next() {
            if (asking !== null && !visible) {
                job = asking
                var maker = win.making.makers.filter(function (own) { return own.id === asking.maker })[0]
                service = maker ? ModelText.service(maker.id, maker.name) : ""
                open()
            }
        }
        onAnswered: yes => { if (job !== null) win.agent("answer_making", { job: job.id, yes: yes }) }
    }
    NotesDialog {
        id: notesDialog
        pins: timelineData.pins
        fpsNum: project.fps_num
        fpsDen: project.fps_den
        canAsk: win.agentStatus.ready === "ready"
        onAddRequested: {
            close()
            win.placeNote(true)
        }
        onGoRequested: pin => {
            close()
            act("seek", { time: String(pin.from) })
        }
        // The words go into the user's own message, to read and change before it is sent.
        onAskRequested: pin => {
            close()
            act("seek", { time: String(pin.from) })
            win.askAbout(qsTr("@note#%1 %2").arg(pin.id).arg(pin.text))
        }
        onAnswered: (pin, answer) => act("set_pin", answer === null ? { pin: pin.id, open: true } : { pin: pin.id, answer: answer })
        onRemoveRequested: pin => act("remove_pin", { pin: pin.id })
    }
    Modal {
        id: noteDialog
        property var area: null
        property var span: null     // {from, to}, or null for the playhead
        title: qsTr("Write a note")
        acceptText: qsTr("Save")
        acceptEnabled: noteText.text.trim() !== ""
        onAboutToShow: {
            noteText.text = ""
            noteText.forceActiveFocus()
        }
        onAccepted: {
            var note = { text: noteText.text }
            if (area !== null)
                note.area = area
            if (span !== null) {
                note.from = span.from
                note.to = span.to
            }
            act("add_pin", note)
        }
        Field {
            id: noteText
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            name: qsTr("What should change here")
            placeholder: qsTr("What should change here")
        }
    }
    ServersDialog {
        id: serversDialog
        servers: win.agentSettings.servers
        hasProject: !!project.folder
        run: win.agent
        onLinkRequested: address => win.openLink(address)
    }
    AgentSettings {
        id: agentSettingsDialog
        onServersRequested: {
            close()
            serversDialog.open()
        }
        onMakingRequested: {
            close()
            generateSettingsDialog.open()
        }
        settings: win.agentSettings
        run: win.agent
        onLinkRequested: address => win.openLink(address)
    }
    Component {
        id: generatePanel
        GeneratePanel {
            making: win.making
            run: win.agent
            onSetupRequested: generateSettingsDialog.open()
            // files are copied into the project's folder, so there has to be one
            onMakeRequested: asked => win.make(asked)
            countUnused: function () { return act("unused_results", {}).data || { count: 0, bytes: 0 } }
            onTidyRequested: (count, bytes) => {
                tidyDialog.count = count
                tidyDialog.bytes = bytes
                tidyDialog.open()
            }
            assets: assetData.assets
            design: win.graphic !== null ? String(inspectorData.clip) : ""
            onAssetAdded: id => act("add_to_timeline", { asset: id })
            onAssetPlaced: id => act("add_picture", { asset: id })
        }
    }
    Component {
        id: mediaPanel
        MediaPanel {
            assets: assetData.assets
            selectedId: win.mediaSelection
            openProject: win.projectFolder
            exportStatus: exportData
            importStatus: importData
            onImportRequested: win.requestImport()
            onImportCancelRequested: act("cancel_import", {})
            onLibraryRequested: win.openLibrary("")
            onAssetSelected: (id, ids) => win.mediaSelection = id
            onAssetAdded: (id, ids) => {
                win.mediaSelection = id
                act("add_to_timeline", ids.length > 1 ? { assets: ids } : { asset: id })
            }
            onAssetDropped: (ids, x, y) => win.addMediaAtDrop(ids, x, y)
            onAssetRemoveRequested: id => win.removeAsset(id)
            onAssetActionRequested: (id, action) => {
                win.mediaSelection = id
                if (action === "sticker") act("add_sticker", { asset: id })
                else if (action === "look") { win.ensureClipSelected(); act("set_lut", { lut: id }) }
                else if (action === "captions") win.transcribe({ asset: id })
                else if (action === "credit") {
                    var asset = assetData.assets.filter(function (a) { return String(a.id) === id })[0]
                    creditDialog.assetId = id
                    creditDialog.fileName = asset ? asset.name : ""
                    creditDialog.credit = asset && asset.credit ? asset.credit : null
                    creditDialog.open()
                }
            }
            onRecentForgotten: path => act("forget_recent", { folder: path })
            onRecentOpened: path => win.openProject(path)
            onExportCancelRequested: act("cancel_export", {})
        }
    }
    Component {
        id: inspectorPanel
        InspectorPanel {
            readonly property bool parts: win.graphic !== null && win.graphic.nodes.length > 0
            inspector: parts ? { clip: inspectorData.clip, sections: win.graphic.sections } : inspectorData
            kitEverywhere: parts
            fonts: win.fontFamilies
            kit: win.project.brand ? win.project.brand.colors : null
            focusSection: shell.tool === "speed" ? "speed" : (shell.tool === "volume" ? "audio" : "")
            onPropertyEdited: (path, value) => act(parts ? "set_node" : "set_property", { path: path, value: value })
            onKeyframeToggled: path => act(parts ? "toggle_node_key" : "toggle_keyframe", { path: path })
        }
    }
    Component {
        id: smartPanel
        SmartPanel {
            readonly property var clip: win.allClips().filter(function (c) { return c.id === inspectorData.clip })[0]
            hasClip: inspectorData.clip !== null
            hasPicture: inspectorData.kind === "video"
            hasPhoto: inspectorData.kind === "image"
            onDevice: inspectorData.sections.some(function (s) { return s.id === "device" })
            hasSound: clip !== undefined && clip.has_audio
            cutout: inspectorData.cutout
            measuring: inspectorData.measuring
            mediaName: {
                var asset = assetData.assets.filter(function (a) { return String(a.id) === win.mediaSelection })[0]
                return asset ? asset.name : ""
            }
            status: smartData
            proxies: proxyData
            transcription: transcribeData
            candidates: win.shorts
            onStartRequested: tool => win.startSmart(tool)
            onCancelRequested: act("cancel_smart", {})
            onCutoutToggled: on => act("set_cutout", { on: on })
            onProxiesToggled: on => act("set_use_proxies", { on: on })
            onShortPicked: (start, end) => {
                if (act("add_short", { asset: win.mediaSelection, start: start, end: end }).ok)
                    shell.toasts.show(qsTr("Added the short to the timeline"), "success")
            }
            onActionRequested: action => {
                if (action === "transcribe") {
                    win.transcribe(win.transcribeTarget)
                } else {
                    act(action, {})
                }
            }
        }
    }
    Component {
        id: filterPanel
        LookPanel {
            name: qsTr("Filters")
            icon: "blend"
            noneLabel: qsTr("None")
            showAmount: true
            hasClip: inspectorData.clip !== null
            lookKind: "filter"
            inspector: inspectorData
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
                Layout.fillHeight: true
                Layout.minimumHeight: Theme.rowTall * 2
                name: qsTr("Effects")
                icon: "sparkles"
                hasClip: inspectorData.clip !== null
                lookKind: "effect"
                inspector: inspectorData
                model: registriesData.effects
                onPicked: id => act("add_effect", { effect: id })
            }
            ScrollArea {
                id: effectList
                visible: inspectorData.effects.length > 0
                name: qsTr("Applied effects")
                Layout.fillWidth: true
                Layout.rightMargin: -Theme.space3 // the lane of its bar
                Layout.fillHeight: true
                Layout.minimumHeight: Theme.rowTall * 2
            EffectParams {
                width: effectList.width - Theme.space3
                effects: inspectorData.effects
                onPropertyEdited: (path, value) => act("set_property", { path: path, value: value })
                onKeyframeToggled: path => act("toggle_keyframe", { path: path })
                onRemoveRequested: uid => act("remove_effect", { uid: uid })
                onMoveRequested: (uid, index) => act("reorder_effect", { uid: uid, index: index })
            }
            }
        }
    }
    Component {
        id: transitionPanel
        ColumnLayout {
            spacing: Theme.space2
            Segmented {
                Layout.fillWidth: true
                name: qsTr("Transition edge")
                model: [{value: "head", label: qsTr("In")}, {value: "tail", label: qsTr("Out")}]
                selection: win.transitionEdge === "head" ? 0 : 1
                onPicked: (index, value) => win.transitionEdge = value
            }
            LookPanel {
                Layout.fillWidth: true
                Layout.fillHeight: true
                name: qsTr("Transitions")
                icon: "split"
                noneLabel: qsTr("None")
                hasClip: inspectorData.clip !== null
                hint: qsTr("Select a clip to edit its transition")
                lookKind: win.transitionEdge
                inspector: inspectorData
                model: registriesData.transitions
                current: applied ? applied.id : ""
                onPicked: id => {
                    act("set_transition", { edge: win.transitionEdge, kind: id })
                }
                showLength: true
                readonly property var applied: win.transitionEdge === "head" ? inspectorData.transition_in : inspectorData.transition_out
                seconds: applied ? Format.ticksToSeconds(applied.amount) : 0.5
                maxSeconds: Math.min(5, Format.ticksToSeconds(inspectorData.duration || 0))
                onLengthMoved: v => act("set_transition", { edge: win.transitionEdge, kind: applied.id,
                                                            duration: String(Format.secondsToTicks(v)) })
                onCleared: act("remove_transition", { edge: win.transitionEdge })
            }
        }
    }
    Component {
        id: animationPanel
        Loader {
            readonly property bool ownLane: item !== null && item.ownLane === true
            // inside of a graphic its parts move, otherwise the clip as a whole
            sourceComponent: win.graphic !== null ? partMotion : clipMotion
        }
    }
    Component {
        id: partMotion
        MotionPanel {
            graphic: win.graphic
            duration: inspectorData.duration
            presets: registriesData.node_animations
            onTried: (preset, slot, part) => act("try_motion", preset === "" ? {} : { preset: preset, slot: slot, part: part })
            onAdded: (preset, slot) => act("add_motion", { preset: preset, slot: slot })
            onChanged: (animation, set) => act("set_motion", { animation: animation, set: set })
            onRemoved: animation => act("remove_motion", { animation: animation })
        }
    }
    Component {
        id: clipMotion
        AnimationPanel {
            inspector: inspectorData
            inOut: registriesData.animations_in_out
            loops: registriesData.animations_loop
            cameras: registriesData.camera_presets
            onDurationMoved: (slot, animation, seconds) => act("set_animation", {
                slot: slot, animation: animation, duration: String(Format.secondsToTicks(seconds))
            })
            onCameraPicked: id => act("set_camera_move", { preset: id })
            onCameraCleared: act("remove_camera_move", {})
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
            onEyedropperRequested: {
                if (!act("start_color_pick", {}).ok)
                    return
                win.pickingColor = true
                shell.toasts.show(qsTr("Tap the colour to remove in the picture"), "info")
            }
            onToggleRequested: enabled => act(enabled ? "set_chroma_key" : "remove_chroma_key", {})
            onPropertyEdited: (path, value) => act("set_property", { path: path, value: value })
        }
    }
    Component {
        id: brandPanel
        BrandPanel {
            id: brandView
            property var listed: ({ kits: [], "default": null })
            function reload() { listed = act("kits", {}).data || listed }
            Component.onCompleted: {
                reload()
                win.needFonts()
            }
            brand: win.project.brand
            kits: listed.kits
            defaultKit: listed["default"] || ""
            fonts: win.fontFamilies
            pictures: assetData.assets.filter(function (asset) { return asset.kind === "image" && !asset.missing })
            onKitPicked: id => act("use_kit", { kit: id })
            onBrandEdited: brand => act("set_brand", { brand: brand })
            onCleared: act("set_brand", { brand: null })
            onSaveRequested: {
                if (act("save_kit", {}).ok)
                    shell.toasts.show(qsTr("Saved. You can pick this kit in other projects"), "success")
                reload()
            }
            onDeleteRequested: id => { act("delete_kit", { kit: id }); reload() }
            onDefaultPicked: id => { act("set_default_kit", id === "" ? {} : { kit: id }); reload() }
            onImportRequested: kitImportDialog.open()
            onExportRequested: kitExportDialog.open()
            onPaletteRequested: asset => {
                var result = act("suggest_palette", { asset: asset })
                if (result.ok)
                    act("set_brand", { brand: Object.assign({}, win.project.brand, { colors: result.data.colors }) })
            }
        }
    }
    Component {
        id: canvasPanel
        CanvasPanel {
            project: win.project
            presets: registriesData.aspect_presets
            assets: assetData.assets
            sizes: registriesData.export_resolutions
            onSizePicked: side => {
                // A small canvas has a rounded ratio; a larger one is made of the ratio that was chosen.
                var ratio = win.project.width / win.project.height
                var named = registriesData.aspect_presets.map(p => p.ratio_w / p.ratio_h).filter(r => Math.abs(r / ratio - 1) < 0.005)[0]
                ratio = named || ratio
                // even sizes: video formats need them
                act("set_canvas", { width: 2 * Math.round(side * Math.max(1, ratio) / 2), height: 2 * Math.round(side * Math.max(1, 1 / ratio) / 2) })
            }
            onRatePicked: (num, den) => act("set_canvas", { width: win.project.width, height: win.project.height, fps_num: num, fps_den: den })
            onAspectPicked: id => act("set_aspect", { preset: id })
            onBackgroundPicked: background => act("set_background", { background: background })
            onColorTried: color => act("try_color", color === null ? {} : { color: color })
            onColorPicked: color => act("set_color", { color: color })
            canShowHdr: ["osx", "ios", "windows"].indexOf(Qt.platform.os) >= 0
            hdrWindow: win.hdrWindowWanted
            hdrOnScreen: hdrLoader.item !== null && hdrLoader.item.showsHdr
            onHdrWindowToggled: on => win.hdrWindowWanted = on
            marking: win.markingHighlights
            onMarkingToggled: on => win.markingHighlights = on
        }
    }
    // ---- working inside of a graphic
    readonly property var graphic: inspectorData.graphic || null
    readonly property bool canOpenGraphic: graphic === null && ["graphic", "text", "sticker"].indexOf(inspectorData.kind) >= 0
    property string drawTool: "select"
    property var drawPicture: null
    property bool showPivot: false
    property string gradientPath: "" // whose handles are on the picture
    property int photoPart: -1 // the part of a photo whose handles are on the picture
    property real cropRatio: 0 // width by height of the shape a crop keeps to, 0: any
    property bool pickAway: false
    property var brushLook: ({ size: 60, softness: 0.5, strength: 1, erase: false, color: "" })
    property var marking: ({ "with": "frame", size: 60, erase: false }) // how a part is marked for a model
    property var extend: null // how far the edges of a picture are pulled out for one
    property bool takingFrom: false // the next press says where a repair takes from
    property bool levelling: false // the next drag over a photo draws a line that should be level
    property var graphicStage: null
    onGraphicChanged: {
        if (graphic === null) {
            drawTool = "select"
            extend = null
        }
    }
    function make(asked) { win.withFolder(function () { win.agent("make", asked) }) }
    // ---- the clipboard of the device
    property string svgBefore: "" // what was there when layers were copied: they are newer
    function arrange(how) {
        if (how === "copy_png" || how === "copy_svg")
            return copyAs(how.slice(5), 1)
        var svg = how === "paste" ? Clipboard.svg() : ""
        if (svg !== "" && svg !== svgBefore) {
            var pasted = act("paste_svg", { text: svg })
            if (pasted.ok && pasted.data && pasted.data.notes.length > 0) {
                lost.lines = pasted.data.notes
                lost.open()
            }
            return pasted
        }
        if (how === "copy" || how === "cut")
            svgBefore = Clipboard.svg()
        return act("arrange_nodes", { how: how })
    }
    function copyAs(format, scale) {
        var made = act("copy_as", { format: format, scale: scale })
        if (!made.ok)
            return made
        if (format === "svg")
            Clipboard.put_text(made.data.text)
        if (format === "svg" || Clipboard.take_picture(made.data.file))
            shell.toasts.show(format === "svg" ? qsTr("Copied as SVG") : qsTr("Copied as a picture"), "success")
        return made
    }
    function useInVideo(id) {
        if (act("still_to_video", { still: id }).ok) {
            timelineShown = true
            shell.toasts.show(qsTr("The picture is on the timeline now. It stays among the pictures, too."), "success")
        }
    }
    readonly property var arrangeMenu: [
        { how: "cut", label: qsTr("Cut"), icon: "scissors", shortcut: "Ctrl+X" },
        { how: "copy", label: qsTr("Copy"), icon: "copy", shortcut: "Ctrl+C" },
        { how: "copy_png", label: qsTr("Copy as a picture"), icon: "image" },
        { how: "copy_svg", label: qsTr("Copy as SVG"), icon: "spline" },
        { how: "paste", label: qsTr("Paste"), icon: "clipboard-paste", shortcut: "Ctrl+V" },
        { how: "duplicate", label: qsTr("Duplicate"), icon: "copy", shortcut: "Ctrl+D" },
        { how: "copy_style", label: qsTr("Copy the look"), icon: "brush", shortcut: "Ctrl+Alt+C" },
        { how: "paste_style", label: qsTr("Paste the look"), icon: "brush", shortcut: "Ctrl+Alt+V", enabled: graphic !== null && graphic.can_paste_style },
        { separator: true },
        { how: "group", label: qsTr("Group"), icon: "group", shortcut: "Ctrl+G" },
        { how: "ungroup", label: qsTr("Ungroup"), icon: "ungroup", shortcut: "Ctrl+Shift+G" },
        { how: "front", label: qsTr("To the front"), icon: "arrow-up", shortcut: "Shift+]" },
        { how: "back", label: qsTr("To the back"), icon: "arrow-down", shortcut: "Shift+[" },
        { separator: true },
        { how: "delete", label: qsTr("Delete"), icon: "trash", shortcut: qsTr("Del"), danger: true }
    ]
    function openGraphic() {
        if (!act("open_graphic", {}).ok)
            return
        shell.tool = "draw"
        if (graphicStage)
            graphicStage.forceActiveFocus()
    }
    Component {
        id: drawPanel
        DrawPanel {
            graphic: win.graphic
            canOpen: win.canOpenGraphic
            tool: win.drawTool
            pivotShown: win.showPivot
            onPivotToggled: on => win.showPivot = on
            gradientPath: win.gradientPath
            kit: win.project.brand ? win.project.brand.colors : null
            onGradientPicked: path => win.gradientPath = path
            cropRatio: win.cropRatio
            levelling: win.levelling
            photoPart: win.photoPart
            onPhotoPartPicked: part => win.photoPart = part
            making: win.making
            run: win.agent
            clip: inspectorData.clip
            room: win.graphic !== null ? [project.width / win.graphic.scale, project.height / win.graphic.scale] : [0, 0]
            marking: win.marking
            extend: win.extend
            onMarkingPicked: marking => win.marking = marking
            onExtendPicked: sides => win.extend = sides
            onMakeRequested: asked => {
                win.extend = null
                win.make(asked)
            }
            onSetupRequested: generateSettingsDialog.open()
            onPhotoRan: (action, args) => {
                act(action, args)
                if (action === "open_crop") {
                    win.cropRatio = 0
                    win.levelling = false
                }
                if (action === "open_mark")
                    win.drawTool = "select"
                if (action === "open_pick") {
                    win.drawTool = "select"
                    win.pickAway = false
                }
                if (action === "open_brush") {
                    win.drawTool = "select"
                    win.takingFrom = false
                    // hiding is what a layer that is seen needs, and showing what a new part does
                    win.brushLook = Object.assign({}, win.brushLook, { erase: args["for"] === "layer" })
                }
            }
            brushLook: win.brushLook
            pickAway: win.pickAway
            onPickAwayToggled: on => win.pickAway = on
            takingFrom: win.takingFrom
            onBrushLookPicked: look => win.brushLook = look
            onTakingToggled: on => win.takingFrom = on
            onCropRatioPicked: ratio => {
                win.cropRatio = ratio
                if (ratio > 0)
                    act("crop_photo", { ratio: ratio })
            }
            onLevellingToggled: on => win.levelling = on
            onGradientEdited: args => act("edit_gradient", args)
            pictures: assetData.assets.filter(function (asset) { return asset.kind === "image" && !asset.missing })
            onToolPicked: (tool, picture) => {
                win.drawPicture = picture === null ? null : Number(picture)
                win.drawTool = tool
                if (win.graphicStage)
                    win.graphicStage.forceActiveFocus()
            }
            onOpenRequested: win.openGraphic()
            onCloseRequested: act("close_graphic", {})
            onArranged: how => win.arrange(how)
            onPointsRequested: on => {
                act(on ? "open_points" : "close_points", {})
                if (win.graphicStage)
                    win.graphicStage.forceActiveFocus()
            }
            onPointsEdited: how => win.graphicStage ? win.graphicStage.changePoints(how) : act("edit_points", { how: how })
            onPathRequested: act("to_path", {})
            onLayerPicked: (id, add) => act("select_nodes", { nodes: [id], add: add })
            onLayerChanged: (id, set) => act("set_layer", { node: id, set: set })
            onLayerMoved: (id, parent, index) => act("move_layer", { node: id, parent: parent, index: index })
        }
    }
    Component {
        id: motionBars
        MotionBars {
            animations: win.graphic ? win.graphic.animations : []
            duration: inspectorData.duration
            playhead: playheadData.playhead - inspectorData.start
            onGestureStarted: act("begin_gesture", {})
            onGestureEnded: act("end_gesture", {})
            onChanged: (animation, from, to) => act("set_motion", { animation: animation, set: { from: Math.round(from), to: Math.round(to) } })
            onPicked: node => act("select_nodes", { nodes: [node] })
            onRemoved: animation => act("remove_motion", { animation: animation })
        }
    }
    property int templatesRevision: 0
    property string batchTable: ""
    Component {
        id: templatePanel
        TemplatePanel {
            id: templateView
            readonly property string subject: String(inspectorData.clip) + ":" + win.project.revision
            readonly property int revision: win.templatesRevision
            function reload() {
                var result = inspectorData.kind === "graphic" ? act("controls", {}) : null
                controls = result !== null && result.ok ? result.data.controls : null
            }
            function list() { templates = win.named((act("templates", {}).data || { templates: [] }).templates, Language.shown) }
            onSubjectChanged: Qt.callLater(reload) // after an undo the other data still tells of the clip that is gone
            onRevisionChanged: list()
            Component.onCompleted: { list(); reload() }
            kit: win.project.brand
            pictures: assetData.assets.filter(function (asset) { return asset.kind === "image" && !asset.missing })
            canBatch: win.project.clip_count > 0
            exporting: exportData.state === "running"
            onAddRequested: id => act("add_template", { template: id })
            onControlEdited: (name, value) => act("set_control", { name: name, value: value })
            onDetachRequested: act("detach_template", {})
            onSaveRequested: name => {
                if (act("save_template", { name: name }).ok)
                    shell.toasts.show(qsTr("Saved. You can add it in other projects"), "success")
                list()
            }
            onDeleteRequested: id => { act("delete_template", { template: id }); list() }
            onImportRequested: templateImportDialog.open()
            onExportRequested: templateExportDialog.open()
            onTableRequested: tableSaveDialog.open()
            onBatchRequested: tableOpenDialog.open()
        }
    }
    Component {
        id: pagePanel
        PagePanel {
            id: pageView
            readonly property string subject: String(inspectorData.clip) + ":" + win.project.revision
            function reload() {
                var result = inspectorData.kind === "page" ? act("controls", {}) : null
                show(String(inspectorData.clip), result !== null && result.ok ? result.data : { controls: null })
            }
            onSubjectChanged: Qt.callLater(reload)
            Component.onCompleted: { reload(); typeWanted() }
            pages: win.named((act("pages", {}).data || { pages: [] }).pages, Language.shown)
            kit: win.project.brand
            pictures: assetData.assets.filter(function (asset) { return asset.kind === "image" && !asset.missing })
            function typeWanted() {
                if (win.wordsWanted === "")
                    return
                wanted = win.wordsWanted
                win.wordsWanted = ""
            }
            Connections {
                target: win
                function onWordsWantedChanged() { pageView.typeWanted() }
            }
            onAddRequested: id => act("add_ready_page", { page: id })
            onControlEdited: (name, value) => act("set_control", { name: name, value: value })
            onCodeEdited: text => {
                var done = act("set_page", { html: text })
                codeError = done.ok ? "" : done.error
                if (done.ok)
                    pageView.showCode()
            }
            onImportRequested: openPageDialog.open()
            onPasteRequested: win.pastePage()
            onSaveRequested: savePageDialog.save(inspectorData.clip)
            onLayersRequested: win.pageToLayers(inspectorData.clip)
        }
    }
    Component {
        id: chartPanel
        ChartPanel {
            id: chartView
            readonly property string subject: String(inspectorData.clip) + ":" + win.project.revision
            function reload() {
                chart = inspectorData.kind === "graphic" ? (act("chart", {}).data || null) : null
            }
            onSubjectChanged: reload()
            Component.onCompleted: reload()
            onAddRequested: (data, set) => act("add_chart", { data: data, set: set })
            onChangeRequested: (data, set) => act("set_chart", { data: data, set: set })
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
            onLibraryRequested: win.openLibrary("sound")
            onSuggestRequested: win.withFolder(function () {
                var made = act("suggest_sounds", {})
                if (made.ok)
                    shell.toasts.show(made.created.length === 1 ? qsTr("1 sound added. Undo takes it away") : qsTr("%1 sounds added. Undo takes all of them away").arg(made.created.length), "info")
            })
            recording: backend.recording
            canRecord: win.canRecord
            onRecordRequested: win.record(true)
            onRecordStopRequested: win.record(false)
            onRecordCancelRequested: { act("pause", {}); act("cancel_voiceover", {}) }
        }
    }
    property string libraryKind: ""
    function openLibrary(kind) {
        libraryKind = kind
        shell.pickPhoneTool("library")
    }
    CreditDialog {
        id: creditDialog
        onSaved: credit => act("set_credit", Object.assign({ asset: assetId }, credit))
    }
    FolderDialog {
        id: libraryFolderDialog
        title: qsTr("Choose a folder for the library")
        property var panel: null
        onAccepted: {
            act("set_library_folder", { folder: selectedFolder.toString() })
            if (panel)
                panel.look()
        }
    }
    Component {
        id: libraryPanel
        LibraryPanel {
            id: libraryView
            kind: win.libraryKind
            canFolder: !Theme.touch
            // files are copied into the project's folder, so there has to be one
            run: function (action, args) {
                if (action !== "add_from_library" || project.folder)
                    return act(action, args)
                win.withFolder(function () { act(action, args) })
                return ({ ok: false })
            }
            onFolderRequested: {
                libraryFolderDialog.panel = libraryView
                libraryFolderDialog.open()
            }
        }
    }
    Component {
        id: stickerPanel
        StickerPanel {
            included: win.includedEntries.filter(function (e) { return e.icon === "image" })
            images: assetData.assets.filter(function (a) {
                return a.kind === "image" && Object.values(win.includedAssets).indexOf(String(a.id)) < 0
            })
            canFollow: ["text", "sticker"].indexOf(inspectorData.kind) >= 0
            onIncludedPicked: key => win.withFolder(function () {
                var asset = win.includedAsset(key)
                if (asset !== "")
                    act("add_sticker", { asset: asset })
            })
            onImagePicked: id => act("add_sticker", { asset: id })
            onImportRequested: win.requestImport()
            onFollowRequested: act("follow_motion", {})
        }
    }
    Component {
        id: colorPanel
        ColorPanel {
            inspector: inspectorData
            ranges: registriesData.hsl_ranges
            luts: win.projectLooks
            included: win.includedEntries.filter(function (e) {
                return e.icon === "pipette" && !win.projectLooks.some(function (look) { return look.file === e.file.split("/").pop() })
            })
            onLutPicked: id => act("set_lut", { lut: id })
            onIncludedPicked: key => win.withFolder(function () {
                var asset = win.includedAsset(key)
                if (asset !== "")
                    act("set_lut", { lut: asset })
            })
            onLutCleared: act("set_lut", {})
            onLutColorsEdited: (id, colors) => act("set_lut_colors", { lut: id, colors: colors })
            scales: registriesData.scopes
            hdr: (win.project.tried_color || win.project.color).range === "hdr"
            generation: win.previewGeneration
            measuring: win.scopesWanted
            onMeasuringToggled: on => win.scopesWanted = on
            onImportRequested: win.requestImport()
            onCurvesEdited: curves => act("set_curves", { curves: curves })
            onHslEdited: shift => act("set_hsl", { shift: shift })
        }
    }
    Component {
        id: captionPanel
        CaptionPanel {
            formats: registriesData.caption_formats
            format: win.captionFormat
            cues: timelineData.captions
            canTranscribe: win.transcribeTarget !== null
            onTranscribeRequested: win.transcribe(win.transcribeTarget)
            fpsNum: project.fps_num
            fpsDen: project.fps_den
            lane: win.captionLane
            openCue: win.captionOpened
            onFormatPicked: f => win.captionFormat = f
            onLanePicked: lane => win.captionLane = lane
            onImportRequested: (lane, language) => {
                win.captionImportLane = lane
                win.captionImportLanguage = language
                captionImportDialog.open()
            }
            onExportRequested: lane => {
                win.captionExportLane = lane
                captionExportDialog.selectedFile = win.suggestedFile(win.captionFormat)
                captionExportDialog.open()
            }
            onAddCueRequested: (text, lane, language) => {
                var args = { text: text, lane: lane }
                if (language !== "") args.language = language
                act("add_cue", args)
            }
            onCueTextEdited: (id, clip, text) => act("update_cue", { cue: id, clip: clip, text: text })
            onCueTimesEdited: (id, clip, start, end) => win.moveCue(id, clip, start, end)
            onCueOpened: (key, start) => {
                win.captionOpened = key
                if (key !== "")
                    act("seek", { time: String(start) })
            }
            onCueSplitRequested: (id, clip) => act("split_cue", { cue: id, clip: clip })
            onCueMergeRequested: id => act("merge_cues", { cue: id })
            onCueRemoveRequested: id => act("remove_cue", { cue: id })
            onCueStyleEdited: (id, style) => act("style_cues", { cues: [id], style: style })
            onRemoveAllRequested: act("remove_all_captions", {})
            onAttachPlanRequested: attachPlan = act("attach_captions", { preview: true }).data
            onAttachRequested: {
                act("attach_captions", {})
                attachPlan = null
            }
        }
    }
    Component {
        id: teleprompterPanel
        TeleprompterPanel {
            settings: timelineData.teleprompter
            onSettingsEdited: values => act("set_teleprompter", values)
            onPresentRequested: {
                act("pause", {})
                act("run_teleprompter", { play: false, time: "0", lines: teleprompterPresent.lines })
                teleprompterPresent.open()
            }
            recording: backend.recording
            canRecord: win.canRecord
            onRecordRequested: on => {
                win.record(on)
                if (on && backend.recording)
                    teleprompterPresent.open()
            }
        }
    }

    TeleprompterPresent {
        id: teleprompterPresent
        script: timelineData.teleprompter.script
        fontSize: timelineData.teleprompter.font_size
        mirror: timelineData.teleprompter.mirror
        live: teleprompterLive
        recording: backend.recording
        canRecord: win.canRecord
        onOpened: if (backend.recording) act("run_teleprompter", { lines: lines })
        onPlayRequested: (playing, lines) => act("run_teleprompter", { play: playing, lines: lines })
        onSeekRequested: ticks => act("run_teleprompter", { time: String(ticks) })
        onRecordRequested: on => win.record(on)
    }

    // ---- the phone's start page and sheets ----------------------------------------------------------
    ProjectHome {
        id: home
        canAsk: win.agentStatus.ready === "ready"
        onMakeRequested: text => win.askWhatToMake({ words: text })
        anchors.fill: parent
        anchors.topMargin: win.titleStrip
        recent: recentData
        resumeName: project.dirty || project.clip_count > 0 ? project.name : ""
        resumeUnsaved: project.dirty
        opacity: win.page === "home" ? 1 : 0
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: Theme.durationMed; easing.type: Theme.easing } }
        onResumeRequested: win.page = "editor"
        onNewRequested: win.askWhatToMake(null)
        onOpenRequested: openProjectDialog.open()
        onRecentOpened: path => win.openProject(path)
        library: win.libraryFolder !== ""
        onRecentForgotten: path => act("forget_recent", { folder: path })
        onDeleteRequested: (path, name) => {
            deleteProjectDialog.path = path
            deleteProjectDialog.name = name
            deleteProjectDialog.open()
        }
    }
    Modal {
        id: deleteProjectDialog
        property string path: ""
        property string name: ""
        title: qsTr("Delete this project?")
        acceptText: qsTr("Delete")
        destructive: true
        onAccepted: act("delete_project", { folder: path })
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            text: qsTr("“%1” and the media imported into it are deleted from this device. This cannot be undone.").arg(deleteProjectDialog.name)
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    NewProjectSheet {
        id: newProjectSheet
        presets: registriesData.aspect_presets
        purposes: win.stillPurposes
        canAsk: win.agentStatus.ready === "ready"
        onChosen: project => win.startProject(project)
        onDrawingRequested: drawingDialog.open()
    }
    FileDialog {
        id: drawingDialog
        title: qsTr("Choose an SVG file")
        nameFilters: [qsTr("SVG files (%1)").arg("*.svg")]
        onAccepted: {
            newProjectSheet.close()
            win.startDrawing(selectedFile.toString())
        }
    }
    Modal { // what is not in a file that was written or pasted
        id: lost
        property var lines: []
        title: qsTr("Some things are different there")
        acceptText: qsTr("OK")
        rejectText: ""
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            text: lost.lines.map(Format.told).join("\n")
        }
    }
    FileDialog {
        id: photoDialog
        title: qsTr("Choose a photo")
        currentFolder: StandardPaths.writableLocation(StandardPaths.PicturesLocation)
        nameFilters: [qsTr("Photos (%1)").arg(["jpg", "jpeg", "png", "webp", "heic", "heif", "avif", "tif", "tiff", "bmp"].map(function (e) { return "*." + e }).join(" ")), qsTr("All files (*)")]
        onAccepted: win.startPhoto(win.photoWanted, selectedFile.toString())
        onRejected: win.photoWanted = null
    }
    ExportSheet {
        id: exportSheet
        status: exportData
        // the gallery of a phone takes files, not folders
        presets: registriesData.export_presets.filter(function (p) { return p.kind !== "pictures" })
        resolutions: registriesData.export_resolutions
        canvasWidth: project.width
        canvasHeight: project.height
        canvasFps: project.fps
        playheadTicks: String(playheadData.playhead)
        ranges: win.exportRanges
        hdrProject: win.project.color.range === "hdr"
        available: win.exportColors
        credits: win.exportCredits
        destination: shareSystem === "ios" ? qsTr("When it is done you can save it to Photos or share it")
                                          : qsTr("Saved to the Movies folder on this device")
        system: win.shareSystem
        onShareRequested: backend.shareExport()
        onPhotosRequested: if (!backend.keepExport()) kept = { place: "", failed: 1 }
        onStartRequested: (options, extension) => win.startPhoneExport(options, extension)
        onCancelRequested: act("cancel_export", {})
    }
    Modal {
        id: exportOptionsDialog
        title: qsTr("Export")
        acceptText: qsTr("Choose file")
        onAccepted: {
            win.pendingExport = exportForm.options()
            if (backend.sandboxed && exportForm.severalFiles) {
                exportFolderDialog.open()
                return
            }
            exportDialog.selectedFile = win.suggestedFile(exportForm.extension)
            exportDialog.open()
        }
        ExportForm {
            id: exportForm
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            presets: registriesData.export_presets
            resolutions: registriesData.export_resolutions
            canvasWidth: project.width
            canvasHeight: project.height
            canvasFps: project.fps
            playheadTicks: String(playheadData.playhead)
            ranges: win.exportRanges
            hdrProject: project.color.range === "hdr"
            available: win.exportColors
            credits: win.exportCredits
        }
    }
    Modal {
        id: leaveExportDialog
        property bool confirmed: false
        title: qsTr("An export is running")
        acceptText: qsTr("Stop it and close")
        rejectText: qsTr("Keep exporting")
        destructive: true
        onAccepted: {
            confirmed = true
            act("cancel_export", {})
            win.close()
        }
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            text: qsTr("Closing reframe now stops the export.")
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    FolderDialog {
        id: saveProjectDialog
        title: qsTr("Choose a project folder")
        acceptLabel: qsTr("Save project here")
        onAccepted: win.saveProjectIn(selectedFolder.toString())
        onRejected: {
            win.afterSave = win.placeFor = null
            win.pendingReplace = null
        }
    }
    Modal {
        id: projectPlaceDialog
        title: qsTr("Choose a project folder")
        acceptText: qsTr("Save project here")
        acceptEnabled: projectPlace.text.trim().startsWith("/")
        function start() {
            projectPlace.text = backend.freeFolder(StandardPaths.writableLocation(StandardPaths.MoviesLocation))
            open()
        }
        onAccepted: win.saveProjectIn(projectPlace.text.trim())
        onRejected: {
            win.afterSave = win.placeFor = null
            win.pendingReplace = null
        }
        Column {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            spacing: Theme.space2
            Txt {
                width: parent.width
                text: qsTr("The project and its media are kept in this folder. It is made when it is not there yet.")
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Field {
                id: projectPlace
                width: parent.width
                name: qsTr("Project folder")
                onAccepted: if (projectPlaceDialog.acceptEnabled) projectPlaceDialog.accept()
            }
            Btn {
                text: qsTr("Browse")
                onActivated: projectParentDialog.open()
            }
        }
    }
    FolderDialog {
        id: projectParentDialog
        title: qsTr("Choose the folder for the project's own folder")
        currentFolder: StandardPaths.writableLocation(StandardPaths.MoviesLocation)
        onAccepted: projectPlace.text = backend.freeFolder(selectedFolder.toString())
    }
    ShareSheet {
        id: shareSheet
        // the phone's project list is up while an old project is still loaded behind it
        projectName: win.page === "editor" && win.project.folder ? win.project.name : ""
        onNewProjectRequested: win.guardedReplace(function (discard) {
            var made = win.act("new_project", { width: 1080, height: 1920, discard: discard })
            win.openEditorWith(made)
            if (made.ok)
                backend.pickMedia("shared")
        })
        onAddRequested: backend.pickMedia("shared")
    }
    ImportSheet {
        id: importSheet
        onPhotosRequested: win.importFrom("photos")
        onFilesRequested: win.importFrom("files")
    }
    FileDialog {
        id: importDialog
        title: qsTr("Import media")
        fileMode: FileDialog.OpenFiles
        nameFilters: [qsTr("Media files (%1)").arg(registriesData.import_endings.map(function (e) { return "*." + e }).join(" ")), qsTr("All files (*)")]
        onAccepted: win.importPaths(selectedFiles.map(function (file) { return file.toString() }))
    }
    FolderDialog {
        id: openProjectDialog
        title: qsTr("Open project folder")
        onAccepted: {
            win.openProject(selectedFolder.toString())
        }
    }
    FileDialog {
        id: captionImportDialog
        title: qsTr("Import captions")
        fileMode: FileDialog.OpenFile
        nameFilters: [qsTr("Caption files (*.srt *.vtt *.lrc *.ass)")]
        onAccepted: {
            var args = { path: selectedFile.toString(), lane: win.captionImportLane }
            if (win.captionImportLanguage !== "") args.language = win.captionImportLanguage
            act("import_captions", args)
        }
    }
    FileDialog {
        id: captionExportDialog
        title: qsTr("Export captions")
        fileMode: FileDialog.SaveFile
        defaultSuffix: win.captionFormat
        onAccepted: {
            win.rememberFolder(selectedFile)
            act("export_captions", {
                format: win.captionFormat, lane: win.captionExportLane, path: selectedFile.toString()
            })
        }
    }
    Modal {
        id: timelineExportOptions
        property string draw: "graphics"
        title: qsTr("Export the cut for another editor")
        acceptText: qsTr("Choose file")
        onAccepted: {
            if (backend.sandboxed && draw !== "nothing") {
                timelineFolderDialog.open()
                return
            }
            timelineExportDialog.selectedFile = win.suggestedFile("otio")
            timelineExportDialog.open()
        }
        Column {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            spacing: Theme.space2
            Txt {
                width: parent.width
                text: qsTr("Other editors get the cuts, tracks and names. What they do not know can go along as finished videos without a background.")
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Dropdown {
                width: parent.width
                name: qsTr("What goes along as finished videos")
                model: [{ value: "graphics", label: qsTr("Text, graphics and stickers") },
                        { value: "effects", label: qsTr("Also clips with effects (large files)") },
                        { value: "nothing", label: qsTr("Nothing") }]
                selection: model.findIndex(function (m) { return m.value === timelineExportOptions.draw })
                onPicked: (index, value) => timelineExportOptions.draw = value
            }
        }
    }
    FileDialog {
        id: timelineExportDialog
        title: qsTr("Export the cut for another editor")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "otio"
        nameFilters: [qsTr("OpenTimelineIO (*.otio)")]
        onAccepted: {
            win.rememberFolder(selectedFile)
            win.exportTimeline({ path: selectedFile.toString() })
        }
    }
    FolderDialog {
        id: timelineFolderDialog
        title: qsTr("Choose a folder for the files")
        onAccepted: win.exportTimeline({ path: win.fileIn(selectedFolder, "otio"), keep_existing: true })
    }
    Modal {
        id: timelineReport
        property var lost: []
        property int drawing: 0
        title: drawing > 0 ? qsTr("The cut is being exported") : qsTr("The cut is exported")
        acceptText: qsTr("Done")
        rejectText: ""
        Column {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            spacing: Theme.space2
            Txt {
                width: parent.width
                text: (timelineReport.drawing === 0 ? "" : (timelineReport.drawing === 1
                          ? qsTr("The file is there when one clip is finished. It is in a folder beside it.")
                          : qsTr("The file is there when %n clips are finished. They are in a folder beside it.", "", timelineReport.drawing)) + " ")
                      + qsTr("The file points to the media in this project's folder. Keep the folder where it is.")
                      + (timelineReport.lost.length > 0 ? " " + qsTr("The other editor does not get:") : "")
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Repeater {
                model: timelineReport.lost
                Txt {
                    required property var modelData
                    width: parent.width
                    muted: true
                    text: "• " + modelData.text + (modelData.count > 1 ? " (" + modelData.count + ")" : "")
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
            }
        }
    }
    FileDialog {
        id: kitImportDialog
        title: qsTr("Open a brand kit")
        fileMode: FileDialog.OpenFile
        nameFilters: [qsTr("Brand kits (*.json)")]
        onAccepted: act("import_kit", { path: selectedFile.toString() })
    }
    FileDialog {
        id: kitExportDialog
        title: qsTr("Share the brand kit")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "json"
        nameFilters: [qsTr("Brand kits (*.json)")]
        onAccepted: {
            win.rememberFolder(selectedFile)
            act("export_kit", { path: selectedFile.toString() })
        }
    }
    FileDialog {
        id: templateImportDialog
        title: qsTr("Open a template file")
        fileMode: FileDialog.OpenFile
        nameFilters: [qsTr("Templates (*.json)")]
        onAccepted: {
            if (act("import_template", { path: selectedFile.toString() }).ok)
                shell.toasts.show(qsTr("Added to your templates"), "success")
            win.templatesRevision++
        }
    }
    FileDialog {
        id: templateExportDialog
        title: qsTr("Share the graphic as a template")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "json"
        nameFilters: [qsTr("Templates (*.json)")]
        onAccepted: {
            win.rememberFolder(selectedFile)
            act("export_template", { path: selectedFile.toString() })
        }
    }
    FileDialog {
        id: tableSaveDialog
        title: qsTr("Save the table to fill in")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "csv"
        nameFilters: [qsTr("Tables (*.csv)")]
        onAccepted: {
            win.rememberFolder(selectedFile)
            act("save_batch_table", { path: selectedFile.toString() })
        }
    }
    FileDialog {
        id: tableOpenDialog
        title: qsTr("Choose the table")
        fileMode: FileDialog.OpenFile
        nameFilters: [qsTr("Tables (*.csv *.tsv *.txt)")]
        onAccepted: {
            win.batchTable = selectedFile.toString()
            batchFolderDialog.open()
        }
    }
    FolderDialog {
        id: batchFolderDialog
        title: qsTr("Choose a folder for the videos")
        onAccepted: act("start_batch", { table: win.batchTable, output: selectedFolder.toString() })
    }
    // where a save dialog opens one file only, the ones beside it need a folder
    FolderDialog {
        id: exportFolderDialog
        title: qsTr("Choose a folder for the files")
        onAccepted: {
            act("start_export", Object.assign({}, win.pendingExport, { output: win.fileIn(selectedFolder, exportForm.extension), keep_existing: true }))
            win.pendingExport = null
        }
    }
    FileDialog {
        id: exportDialog
        title: qsTr("Export")
        fileMode: FileDialog.SaveFile
        defaultSuffix: exportForm.extension
        nameFilters: [exportForm.preset.label + " (*." + exportForm.extension + ")"]
        onAccepted: {
            win.rememberFolder(selectedFile)
            act("start_export", Object.assign({}, win.pendingExport, { output: selectedFile.toString() }))
            win.pendingExport = null
        }
    }
    LanguageDialog {
        id: languageDialog
        language: layoutSettings.language
        onLanguagePicked: code => {
            layoutSettings.language = code
            Language.choose(code)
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
    LicencesDialog {
        id: licencesDialog
        catalog: win.licencesData
        readText: function (file) {
            var reply = JSON.parse(backend.invoke("licence_text", JSON.stringify({ file: file })))
            return reply.ok ? reply.data.text : qsTr("Could not read %1: %2").arg(file).arg(Format.told(reply.error))
        }
    }
    Shortcut { sequences: win.sequencesFor("save"); onActivated: win.save() }
    Shortcut { sequences: win.sequencesFor("open"); onActivated: openProjectDialog.open() }
    Shortcut { sequences: win.sequencesFor("new")
               onActivated: win.askWhatToMake(null) }
    Modal {
        id: discardDialog
        title: qsTr("Discard unsaved changes?")
        acceptText: qsTr("Discard")
        destructive: true
        onRejected: win.pendingReplace = null
        onAccepted: win.finishReplace(true)
        Column {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            spacing: Theme.space3
            Txt {
                width: parent.width
                text: qsTr("“%1” has changes that are not saved. Save it first, or discard the changes.").arg(project.name)
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Btn {
                width: parent.width
                text: qsTr("Save first")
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
        id: discardRecoveryDialog
        title: qsTr("Discard the edits?")
        acceptText: qsTr("Discard")
        destructive: true
        onAccepted: win.discardRecovery()
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            text: qsTr("The project stays as it was last saved. This cannot be undone.")
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    Modal {
        id: resetShortcutsDialog
        title: qsTr("Reset all shortcuts?")
        acceptText: qsTr("Reset")
        destructive: true
        onAccepted: win.resetShortcuts()
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            text: qsTr("Every key you changed goes back to its default. This cannot be undone.")
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    Modal {
        id: recoveryDialog
        title: qsTr("Recover unsaved edits?")
        acceptText: qsTr("Recover")
        rejectText: qsTr("Decide later")
        onAccepted: win.recoverEdits()
        Column {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            spacing: Theme.space3
            Txt {
                width: parent.width
                text: (project.recovery_pending === 1
                       ? qsTr("\u201C%1\u201D has 1 edit from a session that closed unexpectedly. Recover it, or discard it to continue from the last save.")
                       : qsTr("\u201C%1\u201D has %n edits from a session that closed unexpectedly. Recover them, or discard them to continue from the last save.", "", project.recovery_pending))
                      .arg(project.name)
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Btn {
                text: qsTr("Discard the edits")
                variant: "ghost"
                onActivated: {
                    recoveryDialog.close()
                    win.discardRecovery()
                }
            }
        }
    }
}
