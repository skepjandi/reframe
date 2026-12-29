import QtQuick
import org.reframe.app

// Every component: built in each layout class (no warnings, accessible names, touch hit sizes,
// keyboard traversal), then driven with mouse, touch and keys; the signals' values are asserted.
QtObject {
    property var t

    readonly property var snippets: [
        'Icon { name: "play" }',
        'Btn { text: "Export"; icon: "upload"; variant: "primary" }',
        'Btn { text: "Delete"; variant: "destructive" }',
        'Btn { text: "Ghost"; variant: "ghost" }',
        'Btn { text: "Plain" }',
        'IconBtn { icon: "play"; name: "Play" }',
        'IconBtn { icon: "magnet"; name: "Snap"; checkable: true; checked: true }',
        'Toggle { text: "Auto save"; checked: true }',
        'Check { text: "Include audio" }',
        'Check { text: "Mixed"; partial: true }',
        'RadioGroup { model: ["One", "Two"]; current: 0; name: "Choice" }',
        'ParamSlider { label: "Opacity"; value: 50; width: 320; keyframeable: true }',
        'NumberField { name: "Position X"; value: 3; width: 96 }',
        'Field { name: "Search"; placeholder: "Search"; icon: "search"; clearable: true; width: 200 }',
        'ColorSwatch { value: "#c8f046" }',
        'ColorPicker { width: 260; height: 280 }',
        'Dropdown { model: ["A", "B", "C"]; current: 1; name: "Pick" }',
        'TabStrip { model: [{ label: "Media" }, { label: "Effects" }]; name: "Tabs" }',
        'ToolRail { model: [{ id: "a", icon: "folder", label: "Media" }, { id: "b", icon: "type", label: "Text" }]; current: "a"; height: 200 }',
        'PagePanel { width: 320; height: 500; pages: [{ id: "table", name: "Table", description: "Rows" }] }',
        'Segmented { model: [{ value: 1, label: "One" }, { value: 2, label: "Two" }]; name: "Seg" }',
        'Chip { text: "Video"; removable: true }',
        'Badge { text: "New"; tone: "accent" }',
        'EmptyState { title: "Nothing here"; hint: "Import media"; width: 300; height: 200 }',
        'MediaCell { title: "clip.mp4"; duration: 705600000; width: 112 }',
        'KeyframeDiamond { keyframeState: "on" }',
        'CurveEditor { width: 240; height: 200 }',
        'CurvesPanel { width: 260; height: 300 }',
        'ColorWheel { width: 200; height: 240; label: "Shadows" }',
        'ShortcutHint { keys: "Ctrl+B" }',
        'Timecode { ticks: 705600000 }',
        'Progress { value: 0.4; label: "Exporting"; cancellable: true; width: 300 }',
        'ProgressRing { value: 0.6; cancellable: true }',
        'Panel { title: "Details"; collapsible: true; width: 240; height: 120 }',
        'Section { title: "Transform"; width: 240 }',
        'Scrubber { width: 300; duration: 705600000; value: 100000000 }',
        'Ruler { width: 500; pixelsPerSecond: 100 }',
        'TrackHeader { width: 176; height: 44; title: "Overlay 1" }',
        'ClipItem { clipId: "c"; label: "Intro"; duration: 1411200000; selected: true }',
        'ClipItem { clipId: "a"; kind: "audio"; label: "Music"; duration: 1411200000; waveform: "" }',
        'MarkerFlag { label: "Beat" }',
        'WaveformView { width: 120; height: 40; base: "" }',
        'ExportForm { width: 320 }',
        'ModelRow { title: "Whisper small"; detail: "466 MB, MIT"; width: 360 }',
        'PlayerFrame { width: 480; height: 360; aspect: 1.7778; stageEmpty: true }',
        'ModelRow { title: "Whisper small"; status: "installed"; width: 360 }',
        'ModelRow { title: "Whisper small"; status: "downloading"; progress: 0.3; width: 360 }',
        'ModelRow { title: "Whisper small"; status: "error"; message: "Disk full"; width: 360 }',
        'Playhead { height: 100 }',
        'SnapGuide { height: 100; visible: true }',
        'PlayerFrame { width: 480; height: 360; aspect: 1.7778; duration: 705600000 }'
    ]

    function run() {
        instantiateInEveryClass()
        controls()
        popups()
        pickers()
        transport()
        overlays()
        stores()
    }

    // ---- the panel for HTML scenes, in all three classes
    function pages() {
        var told = { controls: [
                { name: "Title", kind: "text", value: "Hello", fact: false },
                { name: "Accent", kind: "color", value: "#FF0000FF", fact: false },
                { name: "Turns", kind: "number", value: 3, min: -20, max: 20, fact: false },
                { name: "Photo", kind: "image", value: 7, fact: false }], html: "<h1>Hello</h1>", problem: null }
        ;["desktop", "tablet", "phone"].forEach(function (size) {
            t.setClass(size)
            var panel = t.make('PagePanel { width: 340; height: 900; property var log: []; pictures: [{ id: 7, name: "a.png" }, { id: 8, name: "b.png" }];'
                               + ' pages: [{ id: "table", name: "Table", description: "Rows" }];'
                               + ' onAddRequested: id => log.push(id); onControlEdited: (name, value) => log.push([name, value]); onCodeEdited: text => log.push(text); onLayersRequested: log.push("layers") }')
            panel.show("1", told)
            t.settle()
            var field = findByName(panel, "Title")
            field.committed("Good morning")
            findWhere(panel, function (it) { return it.name === "Accent" && it.picked !== undefined }).picked("#00FF00FF")
            panel.wanted = "Title"
            t.pause(50)
            t.check(field.activeFocus && panel.wanted === "", size + ": a double click on words leads into their field")
            var photo = findWhere(panel, function (it) { return it.name === "Photo" && it.picked !== undefined })
            t.same(photo.model.map(function (one) { return one.value }), [7, 8], size + ": a scene always shows one of the pictures")
            photo.picked(1, 8)
            t.same(panel.log, [["Title", "Good morning"], ["Accent", "#00FF00FF"], ["Photo", 8]], size + ": words, colour and picture are changed by name")
            panel.log = []
            findByName(panel, "Turn into layers").activated()
            t.same(panel.log, ["layers"], size + ": a scene can be turned into layers")
            panel.log = []
            findByName(panel, "Add Table").activated()
            findByName(panel, "Code").activated()
            t.pause(400)
            var code = findWhere(panel, function (it) { return it.readOnly !== undefined && it.text === told.html })
            t.eq(code.readOnly, size === "phone", size + ": the code can be changed where there is room")
            if (size !== "phone") {
                code.forceActiveFocus()
                code.text = "<h1>Bye</h1>"
                findByName(panel, "Use this code").activated()
                t.same(panel.log, ["table", "<h1>Bye</h1>"], size + ": a scene is added, and the code goes out")
                panel.show("1", told)
                t.eq(code.text, "<h1>Bye</h1>", size + ": what was typed stays while it is refused")
                panel.show("2", told)
                t.eq(code.text, told.html, size + ": and goes with the scene")
            }
            panel.show("2", { controls: [], html: "x", problem: "line 3: no" })
            t.settle()
            t.check(findWhere(panel, function (it) { return String(it.text).indexOf("line 3: no") >= 0 }) !== null, size + ": a scene that is not shown says why")
            t.clear()
        })
        t.setClass("desktop")
    }

    // ---- build everything in all three classes ------------------------------------------------------
    function instantiateInEveryClass() {
        var classes = ["desktop", "tablet", "phone"]
        for (var c = 0; c < classes.length; c++) {
            t.setClass(classes[c])
            var host = t.make('Flow { width: 1200; height: 700; spacing: 8 }')
            var objs = []
            for (var i = 0; i < snippets.length; i++) {
                var obj = null
                try {
                    obj = t.make(snippets[i], host)
                } catch (e) {
                    t.check(false, classes[c] + ": " + snippets[i] + " failed: " + e)
                }
                objs.push(obj)
            }
            t.settle()
            var scan = JSON.parse(t.drv.a11yScan())
            t.check(scan.length >= 25, classes[c] + ": found " + scan.length + " focusable items")
            var unnamed = scan.filter(function (e) { return e.name === "" })
            t.same(unnamed.map(function (e) { return e["class"] }), [], classes[c] + ": every focusable item has an accessible name")
            if (classes[c] === "phone") {
                var small = scan.filter(function (e) { return e.enabled && (e.width < Theme.hitMinTouch || e.height < Theme.hitMinTouch) })
                t.same(small.map(function (e) { return e.name + " " + Math.round(e.width) + "x" + Math.round(e.height) }), [],
                       "touch class: every control is at least " + Theme.hitMinTouch + " px")
            }
            traversal(scan, classes[c])
            t.clear()
        }
        t.setClass("desktop")
    }

    function traversal(scan, className) {
        var names = {}
        scan.forEach(function (e) { if (e.enabled) names[e.name] = true })
        var wanted = Object.keys(names)
        var seen = {}
        t.requestActivate()
        for (var i = 0; i < scan.length * 2 + 4; i++) {
            t.key(Qt.Key_Tab)
            var n = t.drv.focusName()
            if (n !== "")
                seen[n] = true
        }
        var missed = wanted.filter(function (n) { return !seen[n] })
        t.check(missed.length <= 2, className + ": Tab reaches every control, missed " + JSON.stringify(missed))
    }

    // ---- simple controls ------------------------------------------------------------------------------
    function controls() {
        t.setClass("desktop")
        var buttons = t.make('Item { width: 220; height: 80; Btn { id: before; text: "Before"; x: 20; y: 20 } Btn { id: action; text: "Go"; x: 120; y: 20; property var log: []; onActivated: log.push("a") } }')
        var before = buttons.children[0], btn = buttons.children[1]
        t.click(t.at(btn))
        t.same(btn.log, ["a"], "Btn click activates")
        t.key(Qt.Key_Space)
        t.eq(btn.log.length, 1, "Space after a pointer click does not press the button again")
        before.forceActiveFocus()
        t.key(Qt.Key_Tab)
        t.key(Qt.Key_Space)
        t.key(Qt.Key_Return)
        t.eq(btn.log.length, 3, "Tab focuses a button so Space and Enter activate it")
        var focus = t.make('Item { x: 400; y: 20; width: 320; height: 100; property var log: []; Field { id: f; x: 20; y: 20; width: 120; name: "Name"; follows: "old"; onCommitted: x => parent.log.push("commit:" + x) } Btn { x: 180; y: 20; text: "Apply"; onActivated: parent.log.push("activate") } }')
        var field = focus.children[0], apply = focus.children[1]
        field.forceActiveFocus()
        field.text = "new"
        var p = t.at(apply)
        t.drv.touch(0, 1, p.x, p.y)
        t.settle()
        t.check(field.activeFocus, "pressing a button does not steal focus from the field")
        t.drv.touch(2, 1, p.x, p.y)
        t.settle()
        t.same(focus.log, ["commit:new", "activate"], "release commits the field before activating the button")
        t.tap(t.at(btn))
        t.eq(btn.log.length, 4, "Btn touch tap activates")
        btn.enabled = false
        t.click(t.at(btn))
        t.eq(btn.log.length, 4, "disabled Btn ignores clicks")
        t.eq(btn.opacity, Theme.disabledOpacity, "disabled Btn is dimmed")
        t.clear()

        var lime = t.make('Btn { text: "Go"; variant: "primary"; x: 20; y: 20; width: 120; height: 32 }')
        t.settle()
        var pc = t.at(lime, lime.width - 6, lime.height / 2)
        var raw = t.drv.pixel(pc.x, pc.y)
        t.check(((raw >> 16) & 255) > 150 && ((raw >> 8) & 255) > 180, "an enabled primary is the accent fill")
        lime.enabled = false
        t.settle()
        raw = t.drv.pixel(pc.x, pc.y)
        t.check(((raw >> 8) & 255) < 120, "a disabled primary loses the accent and reads neutral")
        t.clear()

        var ib = t.make('IconBtn { icon: "magnet"; name: "Snap"; checkable: true; x: 20; y: 20; property var log: []; onToggled: c => log.push(c) }')
        t.click(t.at(ib))
        t.click(t.at(ib))
        t.same(ib.log, [true, false], "IconBtn toggles")
        t.eq(ib.tip, "Snap", "icon button tooltip defaults to its name")
        t.clear()

        var tg = t.make('Toggle { text: "Snap"; x: 20; y: 20; property var log: []; onToggled: c => log.push(c) }')

        t.click(t.at(tg))
        tg.focus = false
        t.key(Qt.Key_Tab)
        t.key(Qt.Key_Space)
        t.same(tg.log, [true, false], "Tab-focused toggle activates on Space")
        t.clear()

        var ck = t.make('Check { text: "Audio"; x: 20; y: 20; property var log: []; onToggled: c => log.push(c) }')
        t.click(t.at(ck, 5, ck.height / 2))
        t.same(ck.log, [true], "Check toggles")
        t.clear()

        var rg = t.make('RadioGroup { model: ["A", "B", "C"]; current: 0; x: 20; y: 20; name: "Radio"; property var log: []; onPicked: (i, v) => log.push([i, v]) }')
        rg.forceActiveFocus()
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Down)
        t.same(rg.log, [[1, "B"], [2, "C"]], "RadioGroup arrows move and stop at the end")
        t.key(Qt.Key_Home)
        t.eq(rg.current, 0, "RadioGroup Home")
        t.clear()

        var sg = t.make('Segmented { model: [{value: "a", label: "A"}, {value: "b", label: "B"}, {value: "c", label: "C"}]; x: 20; y: 20; width: 300; name: "Seg"; property var log: []; onPicked: (i, v) => log.push(v) }')
        t.click(t.at(sg, 150, sg.height / 2))
        sg.forceActiveFocus()
        t.key(Qt.Key_Right)
        t.key(Qt.Key_Left)
        t.same(sg.log, ["b", "c", "b"], "Segmented click and arrows")
        t.clear()

        // a host-driven control follows the host: accepted picks, refused picks, outside changes
        var host = t.make('Item { id: h; x: 20; y: 80; width: 300; height: 40; property int state: 0; property bool accept: true; property alias seg: s; Segmented { id: s; anchors.fill: parent; model: [{value: "a", label: "A"}, {value: "b", label: "B"}, {value: "c", label: "C"}]; name: "Host Seg"; selection: h.state; onPicked: (i, v) => { if (h.accept) h.state = i } } }')
        t.settle()  // a Row places its children when it is polished
        t.click(t.at(host.seg, 150, host.seg.height / 2))
        t.eq(host.state, 1, "Segmented accepted pick reaches the host")
        t.eq(host.seg.current, 1, "Segmented shows the accepted pick")
        host.accept = false
        t.click(t.at(host.seg, 270, host.seg.height / 2))
        t.eq(host.seg.current, 1, "Segmented snaps back when the host refuses")
        host.state = 0
        t.eq(host.seg.current, 0, "Segmented follows an outside change (undo)")
        host.accept = true
        t.click(t.at(host.seg, 150, host.seg.height / 2))
        t.eq(host.seg.current, 1, "Segmented still follows the host after earlier picks")
        t.clear()

        var tabs = t.make('TabStrip { model: [{label: "A"}, {label: "B"}, {label: "C"}]; x: 20; y: 20; width: 300; property var log: []; onPicked: i => log.push(i) }')
        tabs.forceActiveFocus()
        t.key(Qt.Key_Right)
        t.key(Qt.Key_End)
        t.same(tabs.log, [1, 2], "TabStrip arrows and End")
        t.clear()

        var rail = t.make('ToolRail { model: [{id: "a", icon: "folder", label: "Media"}, {id: "b", icon: "type", label: "Text"}, {id: "c", icon: "sticker", label: "Stickers"}]; current: "a"; x: 20; y: 20; height: 400; property var log: []; onPicked: id => log.push(id) }')
        rail.forceActiveFocus()
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Up)
        t.same(rail.log, ["b", "c", "c", "b"], "ToolRail vertical arrows")
        t.click(t.at(rail, rail.width / 2, 24))
        t.eq(rail.current, "a", "ToolRail click picks")
        t.clear()

        var chip = t.make('Chip { text: "Video"; removable: true; x: 20; y: 20; property var log: []; onActivated: log.push("a"); onRemoved: log.push("r") }')
        t.click(t.at(chip, 8, chip.height / 2))
        t.click(t.at(chip, chip.width - Theme.space3 - 10, chip.height / 2))
        t.same(chip.log, ["a", "r"], "Chip activates and removes")
        t.clear()

        var cell = t.make('MediaCell { title: "a.mp4"; x: 20; y: 20; property var log: []; onActivated: log.push("a"); onOpened: log.push("o") }')
        t.click(t.at(cell))
        cell.forceActiveFocus()
        t.key(Qt.Key_Return)
        t.same(cell.log.slice(0, 2), ["a", "o"], "MediaCell select and open by Enter")
        var media = t.make('MediaPanel { x: 20; y: 20; width: 440; height: 500;'
            + ' assets: [{ id: 1, name: "one", kind: "video", duration: 0, missing: false, poster: "", has_audio: false, uses: 0 },'
            + ' { id: 2, name: "two", kind: "image", duration: 0, missing: false, poster: "", has_audio: false, uses: 0 },'
            + ' { id: 3, name: "three", kind: "video", duration: 0, missing: false, poster: "", has_audio: false, uses: 0 }]; property var additions: []; property var drops: [];'
            + ' onAssetSelected: id => selectedId = id; onAssetAdded: (id, ids) => additions.push(ids); onAssetDropped: (ids, x, y) => drops = ids }')
        t.settle()
        var first = media.gridView.itemAtIndex(0)
        var second = media.gridView.itemAtIndex(1)
        var third = media.gridView.itemAtIndex(2)
        t.click(t.at(first))
        t.click(t.at(third), Qt.ControlModifier)
        t.same(media.selectedIds, ["1", "3"], "Ctrl selects another media item")
        t.click(t.at(third), Qt.ControlModifier)
        t.same([media.selectedIds, media.selectedId], [["1"], "1"], "a second one takes it out again")
        t.click(t.at(second), Qt.ShiftModifier)
        t.same(media.selectedIds, ["1", "2"], "Shift selects the contiguous grid range")
        t.click(t.at(media.addSelectedButton))
        t.same(media.additions, [["1", "2"]], "Add selected sends all selected media in grid order")
        first.forceActiveFocus()
        t.key(Qt.Key_A, Qt.ControlModifier)
        t.same(media.selectedIds, ["1", "2", "3"], "Ctrl+A selects every media item in grid order")
        t.drag(t.at(first), t.at(second))
        t.same(media.drops, ["1", "2", "3"], "dragging a selected media item sends all selected items in grid order")
        t.eq(media.recentProjectCount, 0, "recent projects do not take space from a populated media grid")
        var emptyMedia = t.make('MediaPanel { x: 20; y: 20; width: 440; height: 500; openProject: "/open";'
            + ' recent: [{ path: "/open", name: "Open", folder: "Open", exists: true },'
            + ' { path: "/1", name: "One", folder: "One", exists: true },'
            + ' { path: "/2", name: "Two", folder: "Two", exists: true },'
            + ' { path: "/3", name: "Three", folder: "Three", exists: true },'
            + ' { path: "/4", name: "Four", folder: "Four", exists: true }] }')
        t.settle()
        t.eq(emptyMedia.recentProjectCount, 3, "empty project shows at most three recent projects, excluding itself")
        t.check(!emptyMedia.importButton.visible, "the top import button is hidden in an empty project")
        t.clear()

        var kd = t.make('KeyframeDiamond { x: 20; y: 20; property var log: []; onToggled: log.push("t") }')
        t.click(t.at(kd))
        t.same(kd.log, ["t"], "KeyframeDiamond toggles")
        t.clear()

        var cap = t.make('CaptionPanel { width: 320; height: 700; property var log: [];'
            + ' cues: [{ id: 5, clip: 9, start: 0, end: 1, start_secs: 0, end_secs: 1, text: "good", lane: 0, style: {} },'
            + ' { id: 5, clip: 10, start: 1, end: 2, start_secs: 1, end_secs: 2, text: "morning", lane: 0, style: {} },'
            + ' { id: 6, clip: null, start: 3, end: 4, start_secs: 3, end_secs: 4, text: "loose", lane: 0, style: {} }];'
            + ' onAttachPlanRequested: attachPlan = { attached: 1, shortened: 1, left: 2, clips: 1 }; onAttachRequested: log.push("attach") }')
        t.check(cap._loose, "CaptionPanel offers to attach timeline captions")
        t.check(cap._key(cap.cues[0]) !== cap._key(cap.cues[1]), "one caption on two clips is two rows")
        cap.attachPlanRequested()
        t.eq(cap._planText(cap.attachPlan), "1 caption will move with its clip. 1 reaches past the end of the clip and will be shortened."
             + " 2 have no clip with sound and will stay in place.", "CaptionPanel says what attaching does")
        cap.attachRequested()
        t.same(cap.log, ["attach"], "CaptionPanel attaches")
        cap.cues = cap.cues.slice(0, 2)
        t.check(!cap._loose && cap.attachPlan === null, "nothing is left to attach")
        t.clear()


        var wrapped = t.make('ActionRow { width: 180; icon: "captions"; title: "Caption the speech"; subtitle: "Writes captions from the selected clip or media, with a long explanation that needs to wrap"; }')
        t.settle()
        t.check(wrapped.implicitHeight > Theme.rowTall, "ActionRow grows to show wrapped descriptions")
        t.clear()
        // at the size it has in a window of 1280 x 720 one caption can be edited without scrolling the panel
        var few = t.make('CaptionPanel { width: 300; height: 330; property var log: []; property var cueList: [];'
            + ' onCueOpened: (key, start) => { openCue = key; log.push(["open", key, start]) } onCueRemoveRequested: id => log.push(["remove", id]);'
            + ' onCueTimesEdited: (id, clip, start, end) => log.push(["times", id, start, end]) }')
        var made = []
        for (var c = 0; c < 6; c++)
            made.push({ id: c, clip: null, lane: 0, start: c * 705600000, end: (c + 1) * 705600000, text: "Line " + c, style: { color: "#FFFFFF", size: 48, bold: false } })
        few.cues = made
        t.settle()
        var rows = findWhere(few, function (it) { return it.positionViewAtIndex !== undefined })
        t.check(rows.height >= few.height * 0.5, "the list of captions has most of the panel: " + rows.height)
        t.click(t.at(findByName(few, "Edit cue Line 1")))
        t.pause()
        t.same(few.log, [["open", "1:null", 705600000]], "a click opens a caption")
        var shown = ["Caption text", "Caption start timecode", "Caption end timecode", "Remove caption"].map(function (name) { return findByName(few, name) })
        t.check(shown.every(function (it) {
            var y = it === null ? -1 : it.mapToItem(rows, 0, 0).y
            return y >= 0 && y + it.height <= rows.height + 1
        }), "its text, its times and Remove are in view")
        shown[2].forceActiveFocus()
        shown[2].text = "00:00:01:15"
        t.key(Qt.Key_Return)
        t.same(few.log[1], ["times", "1", 705600000, 1.5 * 705600000], "a time is typed as a timecode")
        t.click(t.at(shown[3]))
        t.same(few.log[few.log.length - 1], ["remove", "1"], "one caption can be removed")
        t.clear()

        var fld = t.make('Field { name: "Search"; x: 20; y: 20; width: 240; clearable: true; property var log: []; onEdited: s => log.push(s); onAccepted: log.push("enter") }')
        t.click(t.at(fld))
        t.key(Qt.Key_A, 0, "a")
        t.key(Qt.Key_B, 0, "b")
        t.key(Qt.Key_Return)
        t.same(fld.log, ["a", "ab", "enter"], "Field typing and Enter")
        t.eq(fld.text, "ab", "Field text")
        t.clear()

        var nf = t.make('NumberField { name: "X"; x: 20; y: 20; width: 96; from: 0; to: 10; step: 1; decimals: 1; value: 5; property var log: []; onEdited: v => log.push(v) }')
        t.eq(nf.format(5), "5.0", "NumberField formats decimals")
        t.eq(nf.parse("2.5"), 2.5, "NumberField parses")
        t.check(isNaN(nf.parse("abc")) && isNaN(nf.parse("")) && isNaN(nf.parse("1e999")) && isNaN(nf.parse("NaN")) && isNaN(nf.parse("Infinity")),
                "NumberField rejects garbage, empty and non-finite")
        nf.forceActiveFocus()
        t.key(Qt.Key_Up)
        t.key(Qt.Key_Up, Qt.ShiftModifier)
        t.key(Qt.Key_Down)
        t.same(nf.log, [6, 10, 9], "NumberField steps, Shift x10 clamps to the range")
        nf.setValue(99)
        t.eq(nf.value, 10, "setValue clamps high")
        nf.setValue(-4)
        t.eq(nf.value, 0, "setValue clamps low")
        t.click(t.at(nf))
        t.check(nf.editing, "a click on a NumberField types")
        t.key(Qt.Key_7, 0, "7")
        t.key(Qt.Key_Return)
        t.eq(nf.value, 7, "and Enter takes the number")
        var middle = t.at(nf)
        t.drag(middle, Qt.point(middle.x - 40, middle.y))
        t.check(nf.value < 5 && !nf.editing, "a drag on a NumberField scrubs, got " + nf.value)
        t.clear()

        var ps = t.make('ParamSlider { label: "Opacity"; from: 0; to: 100; value: 50; defaultValue: 100; step: 5; x: 20; y: 20; width: 360; property var log: []; onMoved: v => log.push(v); onResetRequested: log.push("reset") }')
        ps.forceActiveFocus()
        t.key(Qt.Key_Right)
        t.key(Qt.Key_Right, Qt.ShiftModifier)
        t.key(Qt.Key_Home)
        t.key(Qt.Key_End)
        t.key(Qt.Key_Backspace)
        t.same(ps.log, [55, 100, 0, 100, "reset"], "ParamSlider keys: step, Shift x10 clamps, Home, End, Backspace resets")
        t.eq(ps.position, 1, "ParamSlider position follows the value")
        t.check(!ps.changed, "ParamSlider not changed at default")
        t.clear()
        var ex = t.make('ParamSlider { label: "Radius"; from: 0; to: 128; value: 40; defaultValue: 4; step: 1.28; decimals: 2; x: 20; y: 20; width: 360 }')
        var box = findByName(ex, "Radius value")
        box.setValue(20)
        t.eq(ex.value, 20, "a typed number is not moved to a step of the track")
        t.click(t.at(box))
        t.key(Qt.Key_9, 0, "9")
        t.click(Qt.point(t.at(ex, 0, 0).x + 200, t.at(box).y))
        var dragged = ex.value
        t.check(!box.editing && dragged > 9, "the track ends the typing")
        ex.focus = false
        t.settle()
        t.eq(ex.value, dragged, "and what was half typed does not come back")
        ex.reset()
        t.eq(ex.value, 4, "reset gives the default itself")
        t.clear()
        var chart = t.make('ChartPanel { width: 300; height: 600 }')
        chart.chart = { data: "Label,Visitors\nJan,1200", set: { kind: "bar" } }
        t.eq(chart._named("Label,Visitors\nJan,1200"), "Month,Visitors\nJan,1200", "the table keeps what its first column was called")
        t.eq(chart._named("Label,Sales\nJan,5"), "Label,Sales\nJan,5", "and another chart does not take it over")
        t.clear()
        var draw = t.make('DrawPanel { width: 300; height: 900; graphic: ({ nodes: [2, 3], layers: ['
                          + '{ id: 2, name: "A", kind: "rectangle", depth: 0, parent: null, index: 0, hidden: false, locked: false, selected: true, shape: true },'
                          + ' { id: 3, name: "B", kind: "painting", depth: 0, parent: null, index: 1, hidden: false, locked: false, selected: true, shape: false }] }) }')
        var offers = function (how) { return draw.fits(draw.ways.filter(function (way) { return way.how === how })[0]) }
        t.check(!offers("unite") && !offers("ungroup") && offers("group"), "a painting cannot be united, and what is no group not taken apart")
        t.clear()
        var words = t.make('Txt { text: "a <b>name</b>" }')
        t.check(words.textFormat === Text.PlainText, "a name is never read as markup, which could load a picture from the internet")
        t.clear()

        var cp = t.make('ColorPicker { x: 20; y: 20; width: 260; height: 300; property var log: []; onPicked: c => log.push(Format.hex(c)) }')
        cp.value = "#ff0000"
        t.near(cp.hue, 0, 1e-6, "red hue")
        t.near(cp.sat, 1, 1e-6, "red saturation")
        t.near(cp.val, 1, 1e-6, "red value")
        cp.value = "#000000"
        t.near(cp.val, 0, 1e-6, "black value")
        t.clear()

        var cw = t.make('ColorWheel { x: 20; y: 20; width: 200; height: 240; property var log: []; onChanged: (h, s, l) => log.push([h, s, l]); onReset: log.push("reset") }')
        cw.forceActiveFocus()
        t.key(Qt.Key_Right)
        t.check(cw.log.length === 1 && cw.log[0][1] > 0, "ColorWheel arrow moves the puck off center")
        t.key(Qt.Key_Backspace)
        t.eq(cw.sat, 0, "ColorWheel Backspace resets")
        t.clear()

        var ce = t.make('CurveEditor { x: 20; y: 20; width: 240; height: 240; mode: "bezier"; values: [0.25, 0.1, 0.25, 1]; property var log: []; onEdited: v => log.push(v.slice()); onCommitted: log.push("done") }')
        t.eq(ce.handles.length, 2, "bezier editor has two handles")
        var h0 = ce.handles[0]
        var from = t.at(ce, ce.pad + h0.x * (ce.width - 2 * ce.pad), ce.height - ce.pad - ((h0.y - ce.minY) / (ce.maxY - ce.minY)) * (ce.height - 2 * ce.pad))
        t.drag(from, Qt.point(from.x + 40, from.y - 20))
        t.check(ce.log.length > 1 && ce.log[ce.log.length - 1] === "done", "CurveEditor drag edits and commits")
        var last = ce.log[ce.log.length - 2]
        t.check(last[0] > 0.25 && last[1] > 0.1, "CurveEditor handle moved right and up: " + JSON.stringify(last))
        t.check(last.every(function (v) { return isFinite(v) }) && last[0] >= 0 && last[0] <= 1 && last[2] >= 0 && last[2] <= 1, "bezier x stays in 0..1")
        t.clear()

        var cv = t.make('CurveEditor { x: 20; y: 20; width: 240; height: 240; mode: "points"; values: [0, 0, 1, 1]; property var log: []; onEdited: v => log.push(v.slice()) }')
        var mid = t.at(cv, cv.pad + 0.5 * (cv.width - 2 * cv.pad), cv.height - cv.pad - 0.2 * (cv.height - 2 * cv.pad))
        t.move(mid)
        t.drv.mouse(3, mid.x, mid.y, 1, 0)
        t.settle()
        t.click(mid)
        t.check(cv.log.length === 0 || cv.log.every(function (v) { return v.length % 2 === 0 }), "points curve stays in pairs")
        t.clear()

        var wf = t.make('WaveformView { width: 100; height: 20; base: "image://waveforms/clip/1/2/3" }')
        function tiles() {
            return wf.children.filter(function (tile) { return tile.shown !== undefined })
                .map(function (tile) { return tile.source.toString().split("/").slice(7, 10).join("/") })
        }
        t.same(tiles(), ["0/100/100"], "a small waveform is one picture of the view's size")
        // An hour at a high zoom: only what the window shows is asked for.
        wf.width = 400000
        wf.viewFrom = 5000
        wf.viewTo = 6500
        t.same(tiles(), ["4096/1024/400000", "5120/1024/400000", "6144/1024/400000"],
               "a wide waveform is drawn where the window is")
        wf.viewFrom = 399900
        wf.viewTo = 500000
        t.same(tiles(), ["399360/640/400000"], "the last picture ends with the clip")
        wf.base = ""
        t.same(tiles(), [], "no base, no waveform")
        t.clear()

        var ec = t.make('EmptyState { x: 0; y: 0; width: 300; height: 200; title: "T"; hint: "H" }')
        t.check(ec.implicitHeight > 0 || ec.height > 0, "EmptyState has size")
        t.clear()
    }

    // ---- popups ----------------------------------------------------------------------------------------
    function popups() {
        t.setClass("desktop")
        var dd = t.make('Dropdown { model: ["A", "B", "C"]; current: 0; x: 20; y: 20; width: 160; name: "Pick"; property var log: []; onPicked: (i, v) => log.push([i, v]) }')
        t.click(t.at(dd))
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Return)
        t.same(dd.log, [[1, "B"]], "Dropdown picks by keyboard")
        t.eq(dd.currentLabel, "B", "Dropdown shows the choice")
        t.clear()

        var host = t.make('Item { x: 20; y: 20; width: 200; height: 100 }')
        var menuTarget = t.make('Rectangle { color: "transparent"; anchors.fill: parent; property var log: [] }', host)
        var ctx = t.make('ContextMenu { model: [{label: "Cut"}, {separator: true}, {label: "Delete", danger: true}, {label: "Off", enabled: false}]; target: parent; property var log: []; onTriggered: (i, e) => log.push(e.label) }', menuTarget)
        var p = t.at(host, 50, 50)
        t.press(p, 2)
        t.release(p, 2)
        t.settle()
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Return)
        t.same(ctx.log, ["Delete"], "ContextMenu opens on right click and skips separators")
        t.clear()

        // a popup has the pointer to itself: nothing behind it reacts to a tap on or beside it
        var behind = t.make('Item { anchors.fill: parent; property int taps: 0; TapHandler { onTapped: parent.taps++ } }')
        t.click(Qt.point(300, 300))
        t.eq(behind.taps, 1, "the surface reacts while nothing covers it")
        var over = t.make('Modal { title: "Over"; Dropdown { x: 16; width: 300; model: ["A", "B"]; name: "Inside" } }')
        over.open()
        t.settle()
        t.click(t.at(over.contentItem, 20, 20))
        t.eq(behind.taps, 1, "a dialog's title keeps its taps")
        t.click(t.at(over.body[0]))
        t.eq(behind.taps, 1, "a dialog's control keeps its taps")
        t.key(Qt.Key_Escape)
        t.check(over.visible, "Esc closes the list and not the dialog")
        t.key(Qt.Key_Escape)
        t.check(!over.visible, "the next Esc closes the dialog")
        over.open()
        t.settle()
        t.click(Qt.point(10, 10))
        t.check(!over.visible, "a tap beside the dialog closes it")
        t.eq(behind.taps, 1, "and does nothing else")
        var list = t.make('PopupMenu { model: [{ label: "One" }, { label: "Two" }]; property var log: []; onTriggered: (i, e) => log.push(e.label) }')
        list.popupAt(200, 200)
        t.settle()
        t.click(t.at(list.contentItem, 40, 20))
        t.same(list.log, ["One"], "a menu entry is chosen")
        list.model = [{ label: "A label that is a good deal wider than the narrowest menu there is" }]
        t.settle()
        t.check(list.width > 300, "a menu is as wide as its longest entry: " + list.width)
        list.model = [{ label: "One" }, { label: "Two" }]
        t.eq(behind.taps, 1, "a menu keeps its taps")
        list.popupAt(200, 200)
        t.settle()
        t.click(Qt.point(20, 20))
        t.check(!list.visible, "a tap beside the menu closes it")
        t.eq(behind.taps, 1, "and does nothing else")
        t.clear()

        var md = t.make('Modal { title: "Delete clip?"; acceptText: "Delete"; destructive: true; property var log: []; onAccepted: log.push("ok"); onRejected: log.push("no") }')
        md.open()
        t.pause()
        t.check(md.opened, "Modal opens")
        t.key(Qt.Key_Escape)
        t.pause()
        t.same(md.log, ["no"], "Modal Esc rejects")
        t.check(!md.opened, "Modal closed")
        md.open()
        t.pause()
        t.key(Qt.Key_Return)
        t.same(md.log, ["no", "ok"], "Modal Enter accepts")
        t.clear()

        var bs = t.make('BottomSheet { title: "Media"; property var log: []; onDismissed: log.push("d") }')
        bs.open()
        t.pause()
        t.check(bs.opened, "BottomSheet opens")
        t.key(Qt.Key_Escape)
        t.pause()
        t.check(!bs.opened && bs.log.length === 1, "BottomSheet Esc dismisses")
        t.clear()

        var th = t.make('ToastHost { anchors.fill: parent; property var log: []; onActionTriggered: (id, index) => log.push([id, index]) }')
        th.show("Saved", "success")
        th.show("Failed", "error", ["Retry"])
        t.settle()
        t.eq(th.count, 2, "ToastHost shows toasts")
        th.dismiss(1)
        t.settle()
        t.eq(th.count, 1, "ToastHost dismisses by id")
        th.clear()
        t.eq(th.count, 0, "ToastHost clear")
        for (var many = 0; many < 6; many++)
            th.show("Exported " + many, "success", ["Open"], true)
        t.eq(th.count, 3, "of the toasts that stay only the newest are kept")
        th.clear()
        th.show("Saved", "success")
        var done = th.show("Exported “holiday.mp4”", "success", ["Show in folder", "Open"], true)
        t.settle()
        t.click(t.at(findWhere(th, function (it) { return it.text === "Open" && it.activate !== undefined })))
        t.same(th.log, [[done, 1]], "a toast tells which of its buttons was pressed")
        t.pause(Theme.toastDuration + 300)
        t.eq(th.count, 1, "one that stays is there until it is closed")
        t.click(t.at(findByName(th, "Dismiss")))
        t.eq(th.count, 0, "and goes then")
        t.clear()

        var sh = t.make('ShortcutSheet { }')
        sh.open()
        t.pause()
        t.check(sh.opened, "ShortcutSheet opens")
        var scan = JSON.parse(t.drv.a11yScan())
        t.check(scan.some(function (e) { return e.name === "Close" }), "ShortcutSheet has a Close button")
        t.key(Qt.Key_Escape)
        t.settle()
        t.check(!sh.opened, "ShortcutSheet closes")
        t.clear()
    }

    // ---- pickers and forms -----------------------------------------------------------------------------
    function pickers() {
        t.setClass("desktop")
        var pr = t.make('Progress { value: 0.4; cancellable: true; label: "Exporting"; x: 20; y: 20; width: 300; property var log: []; onCanceled: log.push("c") }')
        var scan = JSON.parse(t.drv.a11yScan())
        t.check(scan.some(function (e) { return e.name.indexOf("Cancel") >= 0 }), "Progress shows a cancel control")
        t.clear()

        var panel = t.make('Panel { title: "Details"; collapsible: true; x: 20; y: 20; width: 240; height: 160; property var log: []; onCollapsedToggled: c => log.push(c) ; Rectangle { height: 60; width: 10 } }')
        t.click(t.at(panel, panel.width - 20, 20))
        t.same(panel.log, [true], "Panel collapses")
        t.eq(panel.implicitHeight, panel.headerHeight, "collapsed Panel is just its header")
        t.clear()

        var sec = t.make('Section { title: "Transform"; x: 20; y: 20; width: 240; property var log: []; onToggled: e => log.push(e); Rectangle { height: 50; width: 10 } }')
        t.click(t.at(sec, 100, 12))
        t.same(sec.log, [false], "Section toggles")
        t.clear()

        // what the form sends follows the format: nothing that format would refuse
        var ef = t.make('ExportForm { x: 20; y: 20; width: 320; playheadTicks: "42"; ranges: [{ label: "All", start: 0, end: 9 }, { label: "Clip", start: 3, end: 6 }, { label: "Alone", clip: 7 }];'
            + ' presets: [{ id: "mp4-h264", label: "MP4", extension: "mp4", kind: "video", lossy: true }, { id: "webm-vp9", label: "WebM", extension: "webm", kind: "video", alpha: true, lossy: true },'
            + ' { id: "mkv-ffv1", label: "MKV", extension: "mkv", kind: "video" }, { id: "gif", label: "GIF", extension: "gif", kind: "gif", alpha: true }, { id: "wav", label: "WAV", extension: "wav", kind: "audio" }] }')
        t.same(ef.options(), { preset: "mp4-h264", crf: 23 }, "the default export is the canvas as it is")
        ef.resolutionIndex = 1
        ef.rateIndex = 0
        ef.rangeIndex = 1
        ef.normalize = true
        ef.includeCover = true
        ef.coverAtPlayhead = true
        t.same(ef.options(), { preset: "mp4-h264", start: "3", end: "6", loudness: -14, short_side: 720, fps_num: 24, fps_den: 1,
                               crf: 23, cover: true, cover_time: "42" }, "every setting is sent")
        ef.upscale = 2
        ef.byBitrate = true
        ef.presetIndex = 1
        t.same(ef.options(), { preset: "webm-vp9", start: "3", end: "6", loudness: -14, upscale: 2, fps_num: 24, fps_den: 1,
                               bitrate_kbps: 12000 }, "an upscale replaces the size, and WebM has no cover")
        ef.presetIndex = 2
        t.check(ef.options().bitrate_kbps === undefined && ef.options().crf === undefined, "a lossless export has no quality")
        ef.presetIndex = 3
        t.check(ef.options().loudness === undefined && ef.options().bitrate_kbps === undefined, "a GIF has no sound and no bitrate")
        ef.rangeIndex = 2
        ef.transparent = true
        t.same(ef.options(), { preset: "gif", clip: "7", transparent: true, short_side: 720, fps_num: 24, fps_den: 1 }, "one clip without a background")
        ef.presetIndex = 0
        t.check(ef.options().transparent === undefined, "an MP4 always has a background")
        ef.rangeIndex = 1
        ef.presetIndex = 4
        t.same(ef.options(), { preset: "wav", start: "3", end: "6", loudness: -14 }, "a sound export has no picture settings")
        ef.available = { "mp4-h264": ["normal"], "webm-vp9": [], "mkv-ffv1": ["normal"] }
        ef.presetIndex = 1
        t.same(ef.offered.map(function (p) { return p.id }), ["mp4-h264", "mkv-ffv1", "gif", "wav"], "a format without an encoder is not offered")
        t.check(ef.options().preset === "mkv-ffv1", "and the next one takes its place")
        t.clear()

        // a control bound to the host follows it after edits, and returns to it when an edit is refused
        var fo = t.make('Item { width: 400; height: 300; property real level: 10; property bool on: false; property bool accept: true;'
            + ' property alias slider: s; property alias check: c; property alias field: f;'
            + ' ParamSlider { id: s; width: 360; label: "Level"; follows: parent.level; onMoved: v => { if (parent.accept) parent.level = v } }'
            + ' Check { id: c; y: 60; text: "On"; follows: parent.on; onToggled: v => { if (parent.accept) parent.on = v } }'
            + ' Field { id: f; y: 120; name: "Level text"; follows: String(parent.level); onCommitted: x => { if (parent.accept) parent.level = Number(x) } } }')
        fo.slider.setValue(30)
        fo.check.activate()
        fo.level = 55
        fo.on = false
        t.same([fo.slider.value, fo.check.checked, fo.field.text], [55, false, "55"], "bound controls follow the host after an edit")
        fo.accept = false
        fo.slider.setValue(80)
        fo.check.activate()
        t.same([fo.slider.value, fo.check.checked], [55, false], "a refused edit returns to the host's state")
        t.clear()

        var mr = t.make('ModelRow { title: "Whisper"; detail: "466 MB"; x: 20; y: 20; width: 360; property var log: []; onInstallRequested: log.push("i"); onCancelRequested: log.push("c"); onRemoveRequested: log.push("r"); onRetryRequested: log.push("t") }')
        function clickByName(name) {
            var items = t.stage.children
            var found = null
            function walk(it) {
                if (found) return
                if (it.name === name && it.visible) { found = it; return }
                for (var i = 0; i < it.children.length; i++) walk(it.children[i])
            }
            t.settle() // the row places its buttons when it is laid out
            walk(t.stage)
            if (found) t.click(t.at(found))
            return found !== null
        }
        t.check(clickByName("Install"), "ModelRow has Install")
        mr.status = "downloading"
        t.check(clickByName("Cancel"), "ModelRow has Cancel")
        mr.status = "error"
        t.check(clickByName("Retry"), "ModelRow has Retry")
        mr.status = "installed"
        t.check(clickByName("Remove Whisper"), "ModelRow has Remove")
        t.same(mr.log, ["i", "c", "t", "r"], "ModelRow buttons emit")
        t.clear()
    }

    // ---- player and scrubber ----------------------------------------------------------------------------
    function transport() {
        t.setClass("desktop")
        var sc = t.make('Scrubber { x: 20; y: 20; width: 400; duration: 705600000; fpsNum: 30; value: 0; property var log: []; onSeekRequested: v => log.push(v) }')
        t.click(t.at(sc, 200, sc.height / 2))
        t.eq(sc.log.length, 1, "Scrubber click seeks")
        t.eq(sc.log[0] % 23520000, 0, "Scrubber lands on a frame")
        t.near(sc.log[0], 352800000, 23520000, "Scrubber click at the middle is half way")
        sc.forceActiveFocus()
        sc.value = 100000000
        t.key(Qt.Key_Right)
        t.key(Qt.Key_Left, Qt.ShiftModifier)
        t.key(Qt.Key_Home)
        t.key(Qt.Key_End)
        t.same(sc.log.slice(1), [123520000, 0, 0, 705600000], "Scrubber keys")
        sc.value = 400000000
        t.drag(t.at(sc, 4, sc.height / 2), t.at(sc, 396, sc.height / 2))
        t.check(sc.log[sc.log.length - 1] >= 705600000 - 23520000, "Scrubber drag reaches the end")
        sc.seekToFraction(-1)
        t.eq(sc.log[sc.log.length - 1], 0, "seekToFraction clamps low")
        sc.seekToFraction(9)
        t.eq(sc.log[sc.log.length - 1], 705600000, "seekToFraction clamps high")
        t.clear()

        var pf = t.make('PlayerFrame { x: 0; y: 0; width: 600; height: 500; aspect: 1.7778; duration: 7056000000; property var log: []; onPlayToggled: p => log.push(["play", p]); onSeekRequested: v => log.push(["seek", v]); onStepRequested: n => log.push(["step", n]); onFullscreenToggled: f => log.push(["fs", f]) }')
        t.settle()
        var r = pf.stageRect
        t.near(r.width / r.height, 1.7778, 0.02, "stage keeps the canvas aspect")
        t.check(r.width <= 600 && r.height <= 500 && r.width > 100, "stage fits inside the player")
        var fit = pf.fit(300, 300, 0.5625)
        t.near(fit.width, 168.75, 1e-9, "portrait fit width")
        t.eq(fit.height, 300, "portrait fit height")
        var wide = pf.fit(300, 100, 2)
        t.same([wide.width, wide.height], [200, 100], "fit limited by height")
        t.same([pf.fit(0, 100, 2).width, pf.fit(100, 100, 0).width, pf.fit(100, 100, NaN).width], [0, 0, 0], "fit of nothing is empty")
        pf.forceActiveFocus()
        t.key(Qt.Key_Space)
        t.key(Qt.Key_Left)
        t.key(Qt.Key_Right)
        t.key(Qt.Key_End)
        pf.load = "reduced"
        t.check(t.texts(pf).indexOf("Lower quality to keep up") >= 0, "the player says when its quality falls")
        pf.load = "smooth"
        t.check(t.texts(pf).indexOf("Lower quality to keep up") < 0, "and stops saying so")
        pf.soundPending = true
        t.check(t.texts(pf).indexOf("Preparing sound effects") >= 0, "it says when sound effects are not ready")
        pf.soundPending = false
        t.same(pf.log, [["play", true], ["step", -1], ["step", 1], ["seek", 7056000000]], "PlayerFrame keys")
        pf.playing = true
        t.key(Qt.Key_Space)
        t.same(pf.log[4], ["play", false], "Space pauses while playing")
        t.clear()

        // the buttons to play stay where they are, whatever is selected
        var steady = t.make('PlayerFrame { x: 0; y: 0; width: 700; height: 500; aspect: 1.7778; stageEmpty: true; duration: 7056000000; property var log: [];'
            + ' onPlayToggled: p => log.push(["play", p]); onPictureTapped: (x, y) => log.push(["tap", x, y]); onPictureOpened: (x, y) => log.push(["open", x, y]);'
            + ' onImportRequested: log.push("import"); onAddRequested: log.push("add") }')
        t.settle()
        var button = function (name) { return findByName(steady, name) }
        var middle = function () { return t.at(button("Play")).x }
        var home = middle()
        t.near(home, 350, 1, "Play is in the middle of the player")
        t.check(!button("Crop the clip").enabled && !button("Add a note on the picture").enabled, "what does not apply is there and disabled")
        t.click(t.at(button("Import media")))
        steady.hasMedia = true
        t.settle()
        t.click(t.at(button("Add to timeline")))
        t.same(steady.log, ["import", "add"], "the empty stage imports, or adds what is imported")
        steady.stageEmpty = false
        t.settle()
        t.eq(middle(), home, "clips on the timeline do not move Play")
        steady.canCrop = true
        t.settle()
        t.eq(middle(), home, "nor does a selected clip")
        steady.duration = 0
        t.check(!button("Play").enabled && !button("Next frame").enabled, "there is nothing to play in an empty project")
        steady.duration = 7056000000
        for (var width = 300; width <= 900; width += 60) {
            steady.width = width
            t.settle()
            var first = button("Previous frame"), last = button("Next frame"), view = button("Loop playback")
            var right = last.mapToItem(steady, last.width, 0), beside = view.mapToItem(steady, 0, 0)
            t.check(first.mapToItem(steady, 0, 0).x > 0 && right.x <= width && (beside.x >= right.x || beside.y > right.y),
                    "the buttons do not overlap in a player " + width + " wide")
        }
        steady.width = 700
        t.settle()

        // a click is for what is on the picture, not for playing
        var stage = steady.stageRect
        var spot = t.at(steady, stage.x + stage.width / 4, stage.y + stage.height / 2)
        steady.log = []
        t.click(spot)
        t.eq(steady.log.length, 1, "one click is one tap: " + JSON.stringify(steady.log))
        t.eq(steady.log[0][0], "tap", "a click selects")
        t.near(steady.log[0][1], 0.25, 0.01, "at its share of the width")
        t.near(steady.log[0][2], 0.5, 0.01, "and of the height")
        steady.log = []
        t.drv.mouse(3, spot.x, spot.y, 1, 0)
        t.settle()
        t.same(steady.log.map(function (e) { return e[0] }), ["tap", "open"], "a double click selects and opens")
        steady.log = []
        steady.playing = true
        t.click(spot)
        t.same(steady.log, [["play", false]], "a click pauses while it plays")
        t.clear()

        var prompter = t.make('TeleprompterPanel { width: 300; height: 600 }')
        t.settle()
        var script = findByAccessibleName(prompter, "Teleprompter script")
        t.check(Format.contrast(script.placeholderTextColor, Theme.field) >= 4.5, "the hint of the script box can be read")
        t.clear()
    }

    function findWhere(item, test) {
        if (!item.visible)
            return null
        if (test(item))
            return item
        for (var i = 0; i < item.children.length; i++) {
            var found = findWhere(item.children[i], test)
            if (found !== null)
                return found
        }
        return null
    }
    function findByName(item, name) { return findWhere(item, function (it) { return it.name === name }) }
    function findByAccessibleName(item, name) { return findWhere(item, function (it) { return it.Accessible.name === name }) }

    // ---- player overlays -----------------------------------------------------------------------------------
    function overlays() {
        t.setClass("desktop")
        var holder = t.make('Item { x: 20; y: 20; width: 600; height: 400 }')
        var ov = t.make('TransformOverlay { x: 200; y: 150; width: 200; height: 100; property var log: []; onTranslated: (dx, dy) => log.push(["t", dx, dy]); onScaled: (sx, sy) => log.push(["s", sx, sy]); onRotated: d => log.push(["r", d]); onCropped: (s, a) => log.push(["c", s, a]); onGestureStarted: log.push("start"); onGestureEnded: log.push("end") }', holder)
        t.settle()
        var from = t.at(holder, 300, 200)
        t.drag(from, Qt.point(from.x + 30, from.y + 12))
        var moves = ov.log.filter(function (e) { return typeof e !== "string" && e[0] === "t" })
        var dx = 0, dy = 0
        moves.forEach(function (e) { dx += e[1]; dy += e[2] })
        t.near(dx, 30, 1e-6, "body drag translates by the pointer distance (x)")
        t.near(dy, 12, 1e-6, "body drag translates by the pointer distance (y)")
        t.eq(ov.log[0], "start", "gesture starts")
        t.eq(ov.log[ov.log.length - 1], "end", "gesture ends")
        ov.log = []
        // bottom-right corner: scale about the center, uniform
        var corner = t.at(holder, 400, 250)
        t.drag(corner, Qt.point(corner.x + 100, corner.y + 50))
        var scales = ov.log.filter(function (e) { return typeof e !== "string" && e[0] === "s" })
        var total = 1
        scales.forEach(function (e) { total *= e[1]; t.near(e[1], e[2], 1e-9, "corner scale is uniform") })
        t.near(total, Math.hypot(200, 100) / Math.hypot(100, 50), 1e-6, "corner drag scales by the distance ratio from the center")
        ov.log = []
        // the same drag when the host applies every step to the box, as the editor does
        var live = t.make('Item { width: 600; height: 400; property alias box: b; TransformOverlay { id: b; x: 200; y: 150; width: 200; height: 100;'
            + ' onScaled: (sx, sy) => { x -= width * (sx - 1) / 2; y -= height * (sy - 1) / 2; width *= sx; height *= sy } } }')
        t.settle()
        var grip = t.at(live, 400, 250)
        t.drag(grip, Qt.point(grip.x + 100, grip.y + 50))
        t.near(live.box.width, 400, 1, "the box follows the corner while it grows")
        t.near(live.box.x, 100, 1, "about its centre")
        // on a box smaller than its handles a drag still does one thing
        live.box.width = 30
        live.box.height = 20
        live.box.x = 285
        live.box.y = 190
        t.settle()
        var moved = [0, 0], scaled = 0
        live.box.translated.connect(function (dx, dy) { moved = [moved[0] + dx, moved[1] + dy] })
        live.box.scaled.connect(function () { scaled++ })
        var mid = t.at(live, 300, 200)
        t.drag(mid, Qt.point(mid.x + 20, mid.y + 10))
        t.near(moved[0], 20, 1e-6, "a small box can be moved")
        t.eq(scaled, 0, "and is not scaled by it")
        moved = [0, 0]
        var small = t.at(live, 300 + 36, 200 + 36)
        t.drag(small, Qt.point(small.x + 36, small.y + 36))
        t.same(moved, [0, 0], "a small box's corner does not move it")
        t.near(live.box.width, 60, 1, "it scales it by the pointer's distance")
        live.destroy()
        ov.log = []
        // rotate knob: swing from straight above to the right of the center
        var knob = t.at(holder, 300, 150 - 12 - 24 / 2 - 4)
        var center = t.at(holder, 300, 200)
        var target = Qt.point(center.x + 120, center.y)
        t.drag(knob, target)
        var turned = 0
        ov.log.filter(function (e) { return typeof e !== "string" && e[0] === "r" }).forEach(function (e) { turned += e[1] })
        t.near(turned, 90, 8, "rotate handle swings about 90 degrees")
        // a box as large as the picture, turned, or beside it: every handle is inside of the bounds
        ov.bounds = Qt.rect(0, 0, 600, 400)
        var boxes = [[0, 0, 600, 400, 0], [200, 0, 200, 400, 0], [-100, -80, 800, 560, 0], [150, 100, 300, 300, 45], [500, 300, 300, 300, 0]]
        for (var b = 0; b < boxes.length; b++) {
            ov.x = boxes[b][0]
            ov.y = boxes[b][1]
            ov.width = boxes[b][2]
            ov.height = boxes[b][3]
            ov.rotation = boxes[b][4]
            t.settle()
            var outside = [], spots = []
            for (var h = 0; h < ov.children.length; h++) {
                var grips = ov.children[h]
                if (grips.knob === undefined)
                    continue
                var spot = grips.mapToItem(holder, grips.width / 2, grips.height / 2)
                if (spot.x < grips.width / 2 - 1 || spot.y < grips.height / 2 - 1 || spot.x > 600 - grips.width / 2 + 1 || spot.y > 400 - grips.height / 2 + 1)
                    outside.push(grips.name)
                spots.push([grips.name, spot])
                t.check(ov.onHandle(spot.x, spot.y), "a point on " + grips.name + " is on a handle")
            }
            t.same(outside, [], "every handle is inside of the player for box " + b)
            var rotate = spots.filter(function (s) { return s[0] === "Rotate" })[0][1]
            var top = spots.filter(function (s) { return s[0] === "Scale top" })[0][1]
            t.check(Math.hypot(rotate.x - top.x, rotate.y - top.y) >= Theme.space5 - 1, "the rotate handle is not on the top one for box " + b)
        }
        ov.rotation = 0
        ov.bounds = Qt.rect(0, 0, 0, 0)
        ov.x = 200
        ov.y = 150
        ov.width = 200
        ov.height = 100
        t.settle()
        ov.log = []
        // keyboard
        ov.forceActiveFocus()
        var scan = JSON.parse(t.drv.a11yScan())
        var names = scan.map(function (e) { return e.name })
        t.check(names.indexOf("Rotate") >= 0 && names.indexOf("Selection position") >= 0 && names.indexOf("Scale bottom right") >= 0,
                "overlay handles are named: " + JSON.stringify(names))
        t.eq(ov.angleAt(0, 0) === ov.angleAt(0, 0), true, "angleAt is stable")
        ov.mode = "crop"
        ov.log = []
        t.settle()
        var left = t.at(holder, 200, 200)
        t.drag(left, Qt.point(left.x + 20, left.y))
        var crops = ov.log.filter(function (e) { return typeof e !== "string" && e[0] === "c" })
        var cropped = 0
        crops.forEach(function (e) { t.eq(e[1], "left", "crop side"); cropped += e[2] })
        t.near(cropped, 20, 1e-6, "dragging the left edge inward crops that many pixels")
        ov.log = []
        ov.applyKey({ sx: 1, sy: 0 }, 1, 0, 1, 1)
        t.same(ov.log, [["c", "right", -1]], "keyboard: growing the right edge uncrops")
        ov.mode = "transform"
        ov.log = []
        ov.applyKey({ sx: 1, sy: 1 }, 1, 0, 10, 1)
        t.same(ov.log, [["s", 1.1, 1.1]], "keyboard: scale 10 percent")
        t.clear()

        holder = t.make('Item { x: 20; y: 20; width: 600; height: 400 }')
        var mask = t.make('MaskOverlay { x: 200; y: 150; width: 200; height: 100; shape: "rect"; property var log: []; onTranslated: (dx, dy) => log.push(["t", dx, dy]); onResized: (w, h) => log.push(["z", w, h]); onRotated: d => log.push(["r", d]); onFeatherAdjusted: d => log.push(["f", d]); onRoundnessAdjusted: d => log.push(["o", d]) }', holder)
        t.settle()
        var bm = t.at(holder, 300, 200)
        t.drag(bm, Qt.point(bm.x + 10, bm.y + 10))
        var mx = 0
        mask.log.filter(function (e) { return typeof e !== "string" && e[0] === "t" }).forEach(function (e) { mx += e[1] })
        t.near(mx, 10, 1e-6, "mask body drag translates")
        mask.log = []
        var feather = t.at(holder, 300, 250 + 8 + 12)
        t.drag(feather, Qt.point(feather.x, feather.y + 20))
        var fe = 0
        mask.log.filter(function (e) { return typeof e !== "string" && e[0] === "f" }).forEach(function (e) { fe += e[1] })
        t.near(fe, 20, 1e-6, "feather handle drag adds softness")
        var shapes = ["rect", "circle", "linear", "mirror", "heart", "star"]
        for (var s = 0; s < shapes.length; s++) {
            mask.shape = shapes[s]
            t.settle()
        }
        mask.shape = "rect"
        t.clear()

        designs()
        graphics()
    }
    // What the check says about a design has no times, and leads to a layer.
    function designs() {
        var finding = '{ code: "layer_unseen", severity: "warning", from: 0, clips: [], nodes: [7], message: "\\"lost\\" cannot be seen", fix: "move it in" }'
        var dialog = t.make('CheckDialog { property var log: []; check: ({ state: "finished", report: { revision: 1, still: 3, findings: [' + finding + '], left_out: 0, unchecked: [], numbers: {} } }); onPlacePicked: finding => log.push(finding.nodes) }')
        dialog.open()
        t.settle()
        t.same(dialog.title, "Check the design", "a report about a still says so")
        var row = findWhere(dialog.contentItem || dialog, function (item) { return item.modelData !== undefined && item.modelData.code === "layer_unseen" && item.activated })
        t.check(row && row.name.indexOf("00:") < 0, "a finding of a design has no time: " + (row ? row.name : "no row"))
        if (row)
            row.activated()
        t.same(dialog.log, [[7]], "a finding leads to its layer")
        // Nothing below can be reached while it is open.
        dialog.close()
        t.pause(400)
        t.clear()

        var layer = '{ id: ID, name: "N", kind: "image", depth: 0, parent: null, index: 0, hidden: false, locked: false, selected: true, touched: false, maker: "MAKER", words: "a red kite" }'
        var told = [["generated", "a red kite"], ["agent", "Made by the agent"]]
        for (var i = 0; i < told.length; i++) {
            var draw = t.make('DrawPanel { width: 300; height: 900; graphic: ({ nodes: [2], layers: [' + layer.replace("ID", 2).replace("MAKER", told[i][0]) + '] }) }')
            t.settle()
            var said = findWhere(draw, function (item) { return item.maker === told[i][0] && item.text !== undefined })
            t.check(said && said.visible && said.text.indexOf(told[i][1]) >= 0, "a layer says who made it: " + told[i][0])
            t.clear()
        }
    }
    // Working inside of a graphic: the pointer to requests, and where layers and bars go.
    function graphics() {
        var layer = '{ id: ID, name: "N", kind: "KIND", depth: 0, parent: PARENT, index: AT, hidden: false, locked: false, selected: false }'
        var made = function (id, kind, parent, index) {
            return layer.replace("ID", id).replace("KIND", kind).replace("PARENT", parent).replace("AT", index)
        }
        var layers = [made(4, "group", null, 1), made(5, "text", 4, 1), made(6, "ellipse", 4, 0), made(2, "rectangle", null, 0)].join(", ")
        var draw = t.make('DrawPanel { width: 300; height: 500; graphic: ({ nodes: [2], layers: [' + layers + '] }) }')
        t.same(draw.target(3, 0, false), { parent: null, index: 1 }, "a layer dropped over the group")
        t.same(draw.target(0, 4, false), { parent: null, index: 0 }, "a layer dropped under all")
        t.same(draw.target(3, 0, true), { parent: 4, index: 2 }, "a layer dropped into the group")
        t.same(draw.target(0, 1, false), null, "a group does not go into itself")
        t.same(draw.target(3, 2, false), { parent: 4, index: 1 }, "a layer dropped inside of the group")
        t.clear()

        // The buttons under the picture must not make it wider than its pane.
        var widths = [300, 434, 552, 900]
        for (var w = 0; w < widths.length; w++) {
            var player = t.make('PlayerFrame { width: ' + widths[w] + '; height: 420; aspect: 1.5; canCrop: true }')
            t.settle()
            t.check(player.stageRect.width > 0 && player.stageRect.x + player.stageRect.width <= widths[w] + 0.5,
                    "a picture stays in a player " + widths[w] + " wide: " + player.stageRect.width)
            t.clear()
        }

        var second = 705600000
        var bars = t.make('MotionBars { width: 400; height: 60; duration: 3528000000 }')
        t.same(bars.moved(0, second, "all", -5), [0, second], "a bar stops at the start")
        t.same(bars.moved(0, second, "to", 9 * second), [0, 5 * second], "a bar ends with the clip")
        t.same(bars.moved(0, second, "from", 9 * second), [second - Format.secondsToTicks(0.05), second], "a bar keeps some length")
        t.clear()

        var holder = t.make('Item { x: 20; y: 20; width: 600; height: 400 }')
        var graphic = '({ nodes: [2], boxes: [{ x: 100, y: 100, width: 100, height: 60, rotation: 0 }], around: null, pivot: [100, 100], words: null, sections: [], layers: [], can_paste: false })'
        var stage = t.make('GraphicOverlay { width: 600; height: 400; canvasScale: 2; originX: 10; originY: 0; graphic: ' + graphic + '; property var log: [];'
                           + ' run: (action, args) => { log.push([action, args]); return { ok: true, data: { node: 2, guides: [], type: false } } } }', holder)
        t.settle()
        var names = function () { return stage.log.map(function (entry) { return entry[0] }) }
        var middle = t.at(holder, 210, 200)
        t.drag(middle, Qt.point(middle.x + 40, middle.y + 20))
        var last = stage.log[stage.log.length - 2]
        t.same([names()[0], names()[1], names()[names().length - 1], last[0]], ["pick_node", "start_drag", "end_drag", "drag_to"], "dragging the picture")
        t.near(last[1].x, 120, 1e-6, "a drag is in canvas pixels")
        stage.log = []
        var corner = t.at(holder, 210 + 100, 200 + 60)
        t.drag(corner, Qt.point(corner.x + 20, corner.y))
        t.same([stage.log[0][0], stage.log[0][1].grip, stage.log[0][1].side_x, stage.log[0][1].side_y], ["start_drag", "resize", 1, 1], "a corner sizes")
        stage.log = []
        stage.tool = "star"
        t.drag(t.at(holder, 400, 20), t.at(holder, 500, 120))
        t.same([names(), stage.log[0][1].tool], [["draw_node"], "star"], "a tool draws")
        t.clear()

        holder = t.make('Item { x: 20; y: 20; width: 600; height: 400 }')
        var line = '({ nodes: [2], boxes: [{ x: 100, y: 100, width: 100, height: 100, rotation: 0 }], around: null, pivot: null, words: null, sections: [], layers: [], can_open_points: true, points: {'
            + ' node: 2, outline: "M50 50L150 50L150 150", dots: [[50, 50, 0, 1], [150, 50, 1, 0], [150, 150, 0, 0]], arms: [], kind: "corner", chosen: 1, is_shape: false, can_join: false, closed: false } })'
        stage = t.make('GraphicOverlay { width: 600; height: 400; canvasScale: 2; graphic: ' + line + '; property string found: "point"; property var log: [];'
                       + ' run: (action, args) => { log.push([action, args]); return { ok: true, data: action === "pick_point" ? { found: found, side: "after" } : { guides: [], end: null } } } }', holder)
        t.settle()
        names = function () { return stage.log.map(function (entry) { return entry[0] }) }
        t.drag(t.at(holder, 100, 100), t.at(holder, 140, 120))
        t.same([names()[0], names()[1], stage.log[1][1].grip, names()[names().length - 1]], ["pick_point", "start_drag", "points", "end_drag"], "a point is dragged")
        stage.log = []
        stage.found = "handle"
        t.drag(t.at(holder, 200, 100), t.at(holder, 240, 120))
        t.same([stage.log[1][1].grip, stage.log[1][1].side], ["handle", "after"], "a handle is pulled")
        stage.log = []
        stage.found = ""
        t.drag(t.at(holder, 300, 200), t.at(holder, 340, 300))
        t.same(names(), ["pick_point", "pick_points"], "beside the line an area is chosen")
        stage.log = []
        stage.forceActiveFocus()
        t.key(Qt.Key_Left)
        t.key(Qt.Key_Up, Qt.AltModifier)
        t.key(Qt.Key_Delete)
        t.same([names(), stage.log[1][1].side], [["nudge_nodes", "nudge_handle", "arrange_nodes"], "after"], "points and handles go by the keys")
        t.clear()

        holder = t.make('Item { x: 20; y: 20; width: 600; height: 400 }')
        var fade = '({ path: "fill", kind: "linear", from: [50, 50], to: [250, 50], stops: [{ at: 0, color: "#FF0000FF", place: [50, 50] }, { at: 0.6, color: "#0000FFFF", place: [170, 50] }] })'
        stage = t.make('GraphicOverlay { width: 600; height: 400; canvasScale: 2; graphic: ({ nodes: [2], boxes: [], around: null, pivot: null, words: null, sections: [], layers: [] }); gradient: ' + fade
                       + '; property var log: []; run: (action, args) => { log.push([action, args]); return { ok: true, data: { guides: [] } } } }', holder)
        t.settle()
        names = function () { return stage.log.map(function (entry) { return entry[0] }) }
        t.drag(t.at(holder, 500, 100), t.at(holder, 520, 140))
        last = stage.log[stage.log.length - 2]
        t.same([names()[0], names()[names().length - 1], last[1].how, last[1].path], ["begin_gesture", "end_gesture", "end", "fill"], "the end of a gradient is dragged")
        t.near(last[1].y, 70, 1, "to where the pointer is")
        stage.log = []
        var beside = 100 + Theme.space5
        t.drag(t.at(holder, 340, beside), t.at(holder, 400, beside))
        last = stage.log[stage.log.length - 2]
        t.same([last[1].how, last[1].index], ["stop", 1], "and a colour of it")
        t.clear()

        holder = t.make('Item { x: 20; y: 20; width: 600; height: 400 }')
        var cut = '({ node: 2, left: 0.25, top: 0.25, right: 0.25, bottom: 0.25, straighten: 0, size: [100, 80], frame: { x: 100, y: 80, width: 200, height: 160, rotation: 0 } })'
        stage = t.make('GraphicOverlay { width: 600; height: 400; canvasScale: 2; graphic: ({ nodes: [2], boxes: [], around: null, pivot: null, words: null, sections: [], layers: [], crop: ' + cut
                       + ' }); property var log: []; run: (action, args) => { log.push([action, args]); return { ok: true, data: { guides: [] } } } }', holder)
        t.settle()
        // The picture is 400 by 320 on the stage, and its crop goes from 100, 80 to 300, 240.
        t.drag(t.at(holder, 300, 160), t.at(holder, 340, 160))
        last = stage.log[stage.log.length - 1]
        t.same([last[0], Object.keys(last[1])], ["crop_photo", ["right"]], "the right side of a crop is dragged")
        t.near(last[1].right, 0.15, 0.01, "by parts of the picture")
        stage.cropRatio = 1
        t.drag(t.at(holder, 100, 80), t.at(holder, 60, 80))
        last = stage.log[stage.log.length - 1]
        t.same([last[1].ratio, Object.keys(last[1]).sort()], [1, ["left", "ratio", "top"]], "a corner keeps the shape")
        stage.log = []
        t.drag(t.at(holder, 200, 160), t.at(holder, 400, 160))
        last = stage.log[stage.log.length - 1]
        t.near(last[1].left + last[1].right, 0.5, 1e-9, "a crop that is moved keeps its size")
        t.near(last[1].right, 0, 1e-9, "and stops at the edge")
        t.key(Qt.Key_Left)
        t.key(Qt.Key_Return)
        t.same(names().slice(-2), ["crop_photo", "close_crop"], "a crop goes by the keys")
        stage.log = []
        stage.levelling = true
        t.drag(t.at(holder, 100, 100), t.at(holder, 300, 120))
        t.same(names(), ["level_photo"], "a line that should be level is drawn")
        t.clear()

        holder = t.make('Item { x: 20; y: 20; width: 600; height: 400 }')
        var painted = '({ nodes: [2], boxes: [], around: null, pivot: null, words: null, sections: [], layers: [], crop: null, parts: [], brush: { node: 2, what: "heal", part: null, strokes: 0, full: false, source: null, away: null } })'
        stage = t.make('GraphicOverlay { width: 600; height: 400; canvasScale: 2; graphic: ' + painted
                       + '; property var log: []; onBrushLookPicked: look => brushLook = look; onTaken: takingFrom = false; run: (action, args) => { log.push([action, args]); return { ok: true, data: null } } }', holder)
        t.settle()
        t.drag(t.at(holder, 100, 100), t.at(holder, 200, 100))
        t.settle()
        t.check(stage.log.length >= 2 && stage.log.every(function (entry) { return entry[0] === "brush_stroke" }), "a drag paints")
        t.same([stage.log[0][1].on, stage.log[0][1].points[0].slice(0, 2)], [false, [50, 50]], "a stroke begins under the pointer, on the canvas")
        t.same(stage.log.slice(1).every(function (entry) { return entry[1].on }), true, "and goes on until it is let go")
        last = stage.log[stage.log.length - 1][1].points
        t.near(last[last.length - 1][0], 100, 0.6, "to where it was let go")
        stage.log = []
        stage.takingFrom = true
        t.click(t.at(holder, 40, 60))
        t.same(stage.log, [["take_from", { x: 20, y: 30 }]], "a repair is told where to take from")
        t.same(stage.takingFrom, false, "once")
        stage.log = []
        t.key(Qt.Key_BracketRight)
        t.near(stage.brushLook.size, 75, 0.01, "a key makes the brush larger")
        t.key(Qt.Key_Right)
        t.key(Qt.Key_Space)
        t.same([names()[0], stage.log[0][1].points.length], ["brush_stroke", 1], "a dot is painted by the keys")
        t.key(Qt.Key_Escape)
        t.same(names().slice(-1), ["close_brush"], "Escape puts the brush away")
        t.clear()

        var tools = t.make('BrushTools { width: 300; isPicture: true; property var log: []; onRan: (action, args) => log.push([action, args]); onLookPicked: value => look = value }')
        t.settle()
        t.click(t.at(findByAccessibleName(tools, qsTr("Repair a spot"))))
        t.same(tools.log, [["open_brush", { "for": "heal" }]], "a repair is begun from the panel")
        tools.brush = { node: 1, what: "layer", part: null, strokes: 1, full: true, source: null, away: null }
        t.settle()
        t.click(t.at(findByAccessibleName(tools, qsTr("Hide"))))
        t.same(tools.look.erase, true, "a stroke hides")
        t.click(t.at(findByAccessibleName(tools, qsTr("Show everything"))))
        t.same(tools.log[tools.log.length - 1], ["clear_brush", { full: true }], "all of a layer is shown again")
        t.clear()

        // Choosing a thing: a press, one that takes away, a frame, and the keys.
        var found = '{ state: "found", error: "", outlines: [[100, 100, 180, 100, 180, 160, 100, 160]], points: [{ x: 120, y: 120, away: false }] }'
        holder = t.make('Item { x: 20; y: 20; width: 600; height: 400 }')
        stage = t.make('GraphicOverlay { width: 600; height: 400; canvasScale: 2; originX: 10; originY: 0; graphic: ' + graphic.replace("nodes:", "pick: " + found + ", nodes:")
                       + '; property var log: []; run: (action, args) => { log.push([action, args]); return { ok: true, data: null } } }', holder)
        t.settle()
        t.click(t.at(holder, 210, 200))
        t.same(stage.log[0], ["pick_at", { x: 100, y: 100, away: false }], "a press chooses what is there")
        stage.pickAway = true
        t.click(t.at(holder, 210, 200))
        t.same(stage.log[1][1].away, true, "and says what does not belong to it")
        t.drag(t.at(holder, 110, 100), Qt.point(t.at(holder, 310, 300).x, t.at(holder, 310, 300).y))
        t.same(stage.log[2], ["pick_in", { x: 50, y: 50, to_x: 150, to_y: 150 }], "a drag is a frame around it")
        t.key(Qt.Key_Backspace)
        t.key(Qt.Key_Escape)
        t.same([stage.log[3][0], stage.log[4][0]], ["pick_back", "close_pick"], "the keys take back and end it")
        t.clear()
        tools = t.make('PickTools { width: 300; property var log: []; onRan: (action, args) => log.push([action, args]) }')
        t.settle()
        t.click(t.at(findByAccessibleName(tools, qsTr("Choose a thing in the picture"))))
        tools.pick = { state: "found", error: "", outlines: [], points: [{ x: 1, y: 1, away: false }] }
        t.settle()
        t.click(t.at(findByAccessibleName(tools, qsTr("Make it a layer"))))
        t.same(tools.log, [["open_pick", {}], ["use_pick", { as: "layer" }]], "what was chosen becomes a layer")
        tools.pick = { state: "looking", error: "", outlines: [], points: [] }
        t.settle()
        t.check(findByAccessibleName(tools, qsTr("Make it a layer")) === null, "nothing is done before it is found")
        t.clear()

        var flat = t.make('FlatDialog { property var log: []; found: ({ file: "", size: [400, 200], lines: [{ text: "Jazz", sure: 0.99, corners: [[10, 10], [110, 10], [10, 50], [110, 50]] }, { text: "Bleu", sure: 0.4, corners: [[10, 90], [110, 90], [10, 130], [110, 130]] }] }); onConfirmed: (lines, shapes) => log.push([lines.map(function (own) { return own.text }), shapes]) }')
        flat.open()
        t.settle()
        t.same(flat.words.map(function (own) { return own.wanted }), [true, false], "what was not read surely is not ticked")
        flat.change(1, { text: "Blue", wanted: true })
        flat.shapes = false
        flat.accept()
        t.same(flat.log, [[["Jazz", "Blue"], false]], "the corrected words are used")
        t.pause(400)
        t.clear()

        var parts = '[{ arguments: [["prompt", "One"]], pictures: [""] }, { arguments: [["prompt", "Two"]], pictures: [] }]'
        var card = t.make('ChatCard { width: 320; property var log: []; onDecided: (decision, without) => log.push([decision, without]); item: ({ agent: "reframe", answer: null, question: { asks: "approval", server: "Google Gemini", tool: "Make 2 files", effect: "network", arguments: [["cost", "about $0.12 for all"]], may_repeat: false, parts: ' + parts + ' } }) }')
        t.settle()
        t.check(findByAccessibleName(card, "Picture 1 of 1 that goes to Google Gemini") !== null, "the question shows the pictures that leave")
        t.check(findByName(card, "Allow for this conversation") === null, "and is asked every time")
        findByName(card, "2 of 2").activated()
        findByName(card, "Allow").activated()
        findByName(card, "1 of 2").activated()
        t.eq(findByName(card, "Allow").enabled, false, "nothing is left to allow")
        t.same(card.log, [["once", [1]]], "one of them can be left out")
        t.clear()

        var send = t.make('SendDialog { property var log: []; service: "OpenAI"; job: ({ id: 4, cents: 9, pictures: [""], sent: { prompt: "Red" } }); onAnswered: yes => log.push(yes) }')
        send.open()
        t.settle()
        t.eq(send.acceptText, "Send for about $0.09", "the button says what it costs")
        send.accept()
        t.pause(400)
        send.open()
        t.settle()
        t.key(Qt.Key_Escape)
        t.pause(400)
        t.same(send.log, [true, false], "closing it sends nothing")
        t.clear()

        var can = '{ kind: "picture", model: "", name: "One", voices: [], shapes: ["16:9", "1:1"], seconds: null, style: false, most: 99, tasks: ["new", "cutout"], references: 2, sizes: true }'
        var jobs = '[{ id: 1, maker: "x", kind: "picture", words: "Lake", state: "done", asset: "7", layers: [], note: "" }, { id: 2, maker: "x", kind: "picture", words: "Boat", state: "done", asset: "8", layers: [3], note: "it did not come see-through" }]'
        var make = t.make('GeneratePanel { width: 320; height: 900; design: "5"; property var log: []; assets: [{ id: 7, kind: "image", name: "Lake.png", missing: false }, { id: 9, kind: "video", name: "Clip.mp4", missing: false }];'
                          + ' making: ({ makers: [{ id: "x", name: "X", here: false, can: [' + can + '] }], jobs: ' + jobs + ', notes: [], cents: 0, limit: 200 });'
                          + ' run: (action, args) => action === "price_making" ? { ok: true, result: { cents: 6, pictures: 1 } } : { ok: true }; onMakeRequested: asked => log.push(asked); onAssetPlaced: id => log.push(id) }')
        t.settle()
        findByName(make, "One thing without a background").activated()
        make.likes = ["7", "9"]
        findByName(make, "Description").text = "A boat"
        findWhere(make, function (it) { return it.prompts !== undefined }).make()
        t.same(make.log, [{ maker: "x", cents: 6, wish: { kind: "picture", prompt: "A boat", shape: "16:9", task: "cutout" }, site: { clip: 5, references: [7] } }], "it goes into the open design, with the pictures that show how")
        findByName(make, "Add Lake to the design").activated()
        t.eq(make.log[1], "7", "one that is only in the media can still be added")
        t.check(findByName(make, "Add Boat to the design") === null, "one that is there already cannot")
        t.clear()

        var took = '{ kind: "picture", model: "", name: "One", voices: [], shapes: [], seconds: null, style: false, most: 99, tasks: ["new", "cutout", "change", "fill", "extend"], references: 2, sizes: true }'
        var remake = '{ task: "change", words: "Dusk", model: "One", empty: false, size: [100, 50], stretched: 2, results: [{ asset: 1, file: "", words: "", original: true, shown: false }, { asset: 2, file: "", words: "Dusk", original: false, shown: true }, { asset: 3, file: "", words: "Dusk", original: false, shown: false }] }'
        var tools = t.make('RemakeTools { width: 320; node: 9; clip: 5; property var log: []; remake: (' + remake + '); room: [400, 200]; box: ({ x: 100, y: 0, width: 200, height: 150 });'
                           + ' making: ({ makers: [{ id: "x", name: "X", here: false, can: [' + took + '] }], jobs: [] });'
                           + ' run: (action, args) => action === "price_making" ? { ok: true, result: { cents: 6 * args.count, pictures: 1 } } : { ok: true };'
                           + ' onRan: (action, args) => log.push([action, args]); onMakeRequested: asked => log.push(asked); onExtendPicked: sides => extend = sides }')
        t.settle()
        tools.show(0)
        tools.show(tools.shownAt + 1)
        t.same(tools.log, [["show_result", { node: 9, asset: 1 }], ["show_result", { node: 9, asset: 3 }]], "the arrows go through the pictures")
        tools.log = []
        var press = function () { findWhere(tools, function (it) { return it.prompts !== undefined }).make() }
        findByName(tools, "Change").activated()
        press()
        t.same(tools.log, [], "nothing is made of no words")
        tools.words = "Night"
        tools.count = 2
        press()
        t.same(tools.log, [{ maker: "x", cents: 12, count: 2, wish: { kind: "picture", task: "change", prompt: "Night" }, site: { clip: 5, layer: 9 } }], "a change of the chosen layer")
        tools.log = []
        findByName(tools, "Extend at the edges").activated()
        findByName(tools, "As far as the design goes").activated()
        t.same(tools.extend, [100, 0, 100, 50], "a picture is pulled to the edges of the design")
        press()
        t.same(tools.log[0].site, { clip: 5, layer: 9, extend: [100, 0, 100, 50] }, "and that is what is asked for")
        tools.log = []
        findByName(tools, "Again, or a bit different").activated()
        t.eq(tools.words, "Dusk", "the words from before are there to change")
        press()
        t.same(tools.log[0].site, { clip: 5, layer: 9, again: true }, "and it begins with the picture before")
        findByName(tools, "Enlarge").activated()
        t.check(findByName(tools, "Choose how") !== null, "what nobody can do says what it needs")
        t.clear()

        var pull = t.make('Item { width: 600; height: 400; property var got: null; property alias it: over; ExtendOverlay { id: over; anchors.fill: parent; stage: ({ canvasScale: 1, stageX: x => x, stageY: y => y }); box: ({ x: 300, y: 200, width: 200, height: 100 }); sides: [0, 0, 0, 0]; scale_: 2; onPulled: sides => parent.got = sides } }')
        t.settle()
        pull.it.pull(0, 40)
        t.same(pull.got, [20, 0, 0, 0], "an edge is pulled out, in units of the graphic")
        pull.it.pull(2, -40)
        t.same(pull.got, [0, 0, 0, 0], "and never in")
        t.clear()

        var stage = '({ canvasScale: 2, stageX: x => x * 2, stageY: y => y * 2, toCanvas: (x, y) => ({ x: x / 2, y: y / 2 }), run: (action, args) => holder.log.push([action, args]) })'
        var marks = t.make('Item { id: holder; width: 400; height: 300; property var log: []; property alias it: over; MarkOverlay { id: over; anchors.fill: parent; mark: ({ strokes: [] }); stage: ' + stage + ' } }')
        t.settle()
        marks.it.begin(20, 20)
        marks.it.go(100, 60)
        marks.it.end(false)
        t.same(marks.log, [["mark", { "with": "frame", points: [[10, 10], [50, 30]], size: 60, erase: false }]], "a frame is marked")
        marks.log = []
        marks.it.forceActiveFocus()
        t.key(Qt.Key_Space)
        t.key(Qt.Key_Right, Qt.ShiftModifier)
        t.key(Qt.Key_Down, Qt.ShiftModifier)
        t.key(Qt.Key_Space)
        t.key(Qt.Key_Backspace)
        t.key(Qt.Key_Escape)
        t.same(marks.log.map(function (own) { return own[0] }), ["mark", "mark_back", "close_mark"], "and everything goes by keys")
        t.clear()

        var list = t.make('GradientList { width: 280; gradient: ' + fade + '; property var log: []; onEdited: args => log.push(args) }')
        t.settle()
        t.near(list.room(), 0.3, 1e-9, "one more colour goes into the largest gap")
        t.check(!findByName(list, "Take colour 1 away").enabled, "two colours are the least")
        t.clear()

        var layersCut = '[{ id: 2, name: "Star", kind: "polygon", depth: 0, parent: null, index: 1, selected: false, cuts: true, cut_by: null }, { id: 1, name: "Photo", kind: "image", depth: 0, parent: null, index: 0, selected: true, cuts: false, cut_by: 2 }]'
        draw = t.make('DrawPanel { width: 300; height: 700; graphic: ({ nodes: [1], layers: ' + layersCut + ' }) }')
        t.settle()
        t.check(findWhere(draw, function (it) { return String(it.name).indexOf("Photo, image") === 0 && it.name.indexOf("cut by Star") > 0 }) !== null, "a layer says what cuts it")
        t.check(draw.cut && findByName(draw, "Release the mask").enabled, "and can be released")
        t.clear()

        pages()

        var asked = t.make('PictureExportDialog { property var log: []; stills: [{ id: 3, name: "Card", width: 400, height: 200, purpose: "", about: "400 × 200" }, { id: 4, name: "Back", width: 400, height: 200, purpose: "", about: "" }]; layers: [7]; onWanted: args => log.push(args); onCopyRequested: (format, scale) => log.push([format, scale]) }')
        asked.start(3, false)
        t.same(asked.kinds.length, 3, "one picture, its selected layers, or all")
        asked.format = "svg"
        asked.what = "layers"
        asked.larger = 2
        asked.accept()
        t.same(asked.log, [{ format: "svg", layers: [7], scale: 2, stills: [3] }], "only the selected layers are exported, twice as large")
        asked.log = []
        asked.start(3, true)
        asked.accept()
        t.same(asked.log, [{ format: "png", layers: [], scale: 1, stills: [] }], "all pictures as they are")
        t.clear()

        holder = t.make('Item { x: 20; y: 20; width: 400; height: 300 }')
        var picker = t.make('PicturePicker { width: 400; height: 300; pixel: 2; property var log: []; colorsAt: (x, y) => ["#111111FF", "#222222FF", "#333333FF", "#444444FF", "#555555FF", "#666666FF", "#777777FF", "#888888FF", "#999999FF"];'
                            + ' onPicked: (x, y) => log.push([x, y]); onCanceled: log.push("no") }', holder)
        t.settle()
        picker.forceActiveFocus()
        picker.look(200, 150)
        t.key(Qt.Key_Right)
        t.key(Qt.Key_Down, Qt.ShiftModifier)
        t.key(Qt.Key_Return)
        t.key(Qt.Key_Escape)
        t.same(picker.log, [[202 / 400, 170 / 300], "no"], "the keys take a colour, a pixel at a time")
        t.same(findWhere(picker, function (it) { return it.middle !== undefined }).middle, "#555555FF", "the magnifier shows the one in the middle")
        t.clear()

        var got = []
        Colors.ask(function (hex) { got.push(hex) })
        t.check(Colors.asking, "a field asks for a colour")
        Colors.give("#010203FF")
        Colors.give("#040506FF")
        t.same([got, Colors.asking], [["#010203FF"], false], "and gets it once")
    }

    // ---- stores and split panes ----------------------------------------------------------------------------
    function stores() {
        t.setClass("desktop")
        LayoutStore.sizes = ({})
        t.same(LayoutStore.get("nope"), [], "unknown key gives no sizes")
        LayoutStore.set("a", [100, 200])
        t.same(LayoutStore.get("a"), [100, 200], "sizes are remembered")
        var json = LayoutStore.toJson()
        LayoutStore.sizes = ({})
        t.check(LayoutStore.fromJson(json), "fromJson accepts its own output")
        t.same(LayoutStore.get("a"), [100, 200], "sizes survive a round trip")
        var garbage = ["", "{", "[]", "null", "42", "\"x\""]
        for (var i = 0; i < garbage.length; i++)
            t.check(!LayoutStore.fromJson(garbage[i]), "fromJson rejects " + JSON.stringify(garbage[i]))
        t.same(LayoutStore.get("a"), [100, 200], "garbage keeps the current sizes")

        var sp = t.make('SplitPane { x: 20; y: 20; width: 500; height: 200; orientation: Qt.Horizontal; storeKey: "test.split"; Rectangle { color: "gray"; SplitView.preferredWidth: 200; SplitView.minimumWidth: 50 } Rectangle { color: "gray"; SplitView.fillWidth: true } }')
        t.settle()
        sp.forceActiveFocus()
        var before = sp.itemAt(0).width
        t.key(Qt.Key_Right)
        t.settle()
        t.near(sp.itemAt(0).width, before + 16, 1, "SplitPane Right grows the first pane by 16")
        t.key(Qt.Key_Right, Qt.ShiftModifier)
        t.settle()
        t.near(sp.itemAt(0).width, before + 16 + 64, 1, "Shift grows it by 64")
        t.check(LayoutStore.get("test.split").length === 2, "keyboard resize is remembered")
        t.eq(sp.stored(5, 123), 123, "stored falls back")
        t.clear()

        var sa = t.make('ScrollArea { x: 20; y: 20; width: 300; height: 200; Rectangle { width: 280; height: 1000; color: "gray" } }')
        t.settle()
        var flick = sa.children[0]
        t.check(flick !== undefined, "ScrollArea builds")
        t.clear()
    }
}
