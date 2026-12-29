import QtQuick
import org.reframe.app

// The timeline: ruler, selection, drag, snap, trim, split, keys, marquee, zoom, pan and touch, with
// the emitted tick values asserted exactly, plus the 500-clip build and scroll budget.
QtObject {
    property var t
    readonly property real tps: Format.ticksPerSecond
    readonly property real fr: 23520000       // one frame at 30 fps

    function run() {
        t.setClass("desktop")
        selection()
        moves()
        packed()
        trims()
        splits()
        reboundKeys()
        keys()
        marquee()
        zoomAndPan()
        ruler()
        applied()
        touchClass()
        performance()
        delegates()
        linkedClips()
        captions()
    }

    // A thin lane for each caption language over the tracks: click, drag, edges, snapping, overlaps.
    function captions() {
        var cue = function (id, lane, start, end, text) {
            return { id: id, clip: null, lane: lane, language: lane ? "es" : null, start: start * tps, end: end * tps, text: text }
        }
        var classes = ["desktop", "phone"]
        for (var c = 0; c < classes.length; c++) {
            t.setClass(classes[c])
            var touch = classes[c] === "phone", label = classes[c] + ": "
            var view = make(touch ? 480 : 1100, 400)
            var plain = view.clipRect("A")
            view.captionOpened.connect(function (id, clip, lane, start) { view.log.push(["caption", id, lane, start]) })
            view.captionTimesEdited.connect(function (id, clip, start, end) { view.log.push(["times", id, start, end]) })
            view.captions = [cue(1, 0, 0.5, 1.5, "One"), cue(2, 0, 2.2, 2.8, "Two"), cue(3, 0, 2.6, 2.9, "Three"), cue(4, 1, 0.5, 1.5, "Uno")]
            t.settle()
            var blocks = function () { return found(view, function (it) { return it.dragEnded !== undefined && it.visible }) }
            var block = function (text) { return blocks().filter(function (b) { return b.text === text })[0] }
            t.eq(blocks().length, 4, label + "each caption has a block")
            t.same(blocks().filter(function (b) { return b.overlaps }).map(function (b) { return b.text }).sort(), ["Three", "Two"], label + "overlaps are marked")
            var main = view.clipRect("A"), one = block("One"), at = one.mapToItem(view, 0, 0)
            t.eq(main.y - plain.y, 2 * view.captionPitch, label + "the tracks are below the captions")
            t.check(at.y + one.height <= main.y && block("Uno").mapToItem(view, 0, 0).y < at.y, label + "the first language is next to the tracks")
            t.near(at.x, view.headerWidth + 50, 1e-6, label + "a block begins where the caption does")
            t.near(one.width, 100, 1e-6, label + "and is as long")
            view.select(["A"])
            view.log = []
            t.click(t.at(one))
            t.same(view.log.filter(function (e) { return e[0] === "caption" }), [["caption", "1", 0, 0.5 * tps]], label + "a click opens the caption")
            t.check(one.selected, label + "and marks it")
            view.snapping = false
            view.log = []
            t.drag(t.at(one), Qt.point(t.at(one).x + 20, t.at(one).y))
            t.same(view.log.filter(function (e) { return e[0] === "times" }), [["times", "1", Math.round(0.7 * tps), Math.round(1.7 * tps)]], label + "a drag moves it")
            view.log = []
            var end = t.at(one, one.width - 3, one.height / 2)
            t.drag(end, Qt.point(end.x + 30, end.y))
            t.same(view.log.filter(function (e) { return e[0] === "times" }), [["times", "1", 0.5 * tps, Math.round(1.8 * tps)]], label + "a drag of its end makes it longer")
            view.snapping = true
            view.log = []
            var start = t.at(one, 3, one.height / 2)
            t.drag(start, Qt.point(start.x - 46, start.y))
            t.same(view.log.filter(function (e) { return e[0] === "times" }), [["times", "1", 0, 1.5 * tps]], label + "an edge snaps as a clip does")
            t.eq(view.log.filter(function (e) { return e[0] === "move" || e[0] === "trim" }).length, 0, label + "no clip is touched")
            var target = view.dropAt(view.headerWidth + 250, main.y + main.height / 2, "video")
            t.eq(target.track, "v1", label + "what is dropped still finds its track")
            var many = []
            for (var i = 0; i < 2000; i++)
                many.push(cue(100 + i, 0, i, i + 0.9, "c" + i))
            view.captions = many
            t.settle()
            t.check(blocks().length < 60, label + "only the captions near the view exist: " + blocks().length)
            view.captions = []
            t.settle()
            t.same(view.clipRect("A"), plain, label + "without captions there is no lane")
            t.clear()
        }
        t.setClass("desktop")
    }
    function found(root, test) {
        var out = test(root) ? [root] : []
        for (var i = 0; i < root.children.length; i++)
            out = out.concat(found(root.children[i], test))
        return out
    }

    function tracks() {
        return [
            { id: "v1", kind: "video", name: "Main", clips: [
                { id: "A", start: 0, duration: 2 * tps, label: "A", sourceOffset: 0, sourceDuration: 10 * tps },
                { id: "B", start: 3 * tps, duration: 2 * tps, label: "B" }] },
            { id: "o1", kind: "overlay", name: "Overlay", clips: [{ id: "C", start: 0, duration: 1 * tps, label: "C" }] },
            { id: "a1", kind: "audio", name: "Music", clips: [
                { id: "M", start: 0, duration: 4 * tps, label: "M" }] },
            { id: "l1", kind: "video", name: "Locked", locked: true, clips: [{ id: "L", start: 6 * tps, duration: 1 * tps, label: "L" }] }
        ]
    }
    function make(w, h) {
        var view = t.make('TimelineView { x: 0; y: 0; width: ' + (w || 1100) + '; height: ' + (h || 400)
            + '; pixelsPerSecond: 100; fpsNum: 30; fpsDen: 1; property var log: [];'
            + ' onClipMoved: (id, from, to, start) => log.push(["move", id, from, to, start]);'
            + ' onClipTrimmed: (id, edge, start, dur) => log.push(["trim", id, edge, start, dur]);'
            + ' onClipsSplit: (ids, at) => ids.forEach(id => log.push(["split", id, at]));'
            + ' onClipsMoved: (ids, delta) => log.push(["moves", ids, delta]);'
            + ' onSelectionEdited: ids => log.push(["select", ids.slice()]);'
            + ' onDeleteRequested: ids => log.push(["delete", ids.slice()]);'
            + ' onSeekRequested: ticks => log.push(["seek", ticks]);'
            + ' onMarkerRequested: ticks => log.push(["marker", ticks]);'
            + ' onClipOpened: id => log.push(["open", id]);'
            + ' onTrackSwitched: (id, prop, v) => log.push(["switch", id, prop, v]) }')
        view.tracks = tracks()
        t.settle()
        return view
    }
    // A magnetic main track has no gaps: its clips change places, and trims push what follows.
    function packed() {
        var view = make()
        var data = [{ id: "v1", kind: "main", name: "Main", magnetic: true, clips: [
            { id: "A", start: 0, duration: 2 * tps, label: "A", sourceOffset: 0, sourceDuration: 3 * tps },
            { id: "B", start: 2 * tps, duration: 2 * tps, label: "B", sourceOffset: 1 * tps, sourceDuration: 3 * tps },
            { id: "C", start: 4 * tps, duration: 1 * tps, label: "C" }] }]
        view.tracks = data
        t.settle()
        function moved() { return view.log.filter(function (e) { return e[0] === "move" }) }
        // the host answers the selection made by the press with new data; the drag must survive it
        view.selectionEdited.connect(function () { view.tracks = JSON.parse(JSON.stringify(data)) })
        var a = center(view, "A")
        t.drag(a, Qt.point(a.x + 120, a.y))
        t.same(moved(), [["move", "A", "v1", "v1", 4 * tps]], "a clip dragged over the middle of the next one goes behind it")
        view.log = []
        var c = center(view, "C")
        t.drag(c, Qt.point(c.x - 420, c.y))
        t.same(moved(), [["move", "C", "v1", "v1", 0]], "and to the front when dragged there")
        view.log = []
        t.drag(center(view, "A"), Qt.point(a.x + 40, a.y))
        t.eq(moved().length, 0, "a short drag changes no order")
        view.log = []
        var tail = edge(view, "A", "end")
        t.drag(tail, Qt.point(tail.x + 300, tail.y))
        t.same(view.log.filter(function (e) { return e[0] === "trim" }), [["trim", "A", "end", 0, 3 * tps]],
               "a packed clip's end can be drawn out over its neighbour, up to the end of its media")
        view.log = []
        var head = edge(view, "B", "start")
        t.drag(head, Qt.point(head.x - 300, head.y))
        t.same(view.log.filter(function (e) { return e[0] === "trim" }), [["trim", "B", "start", 1 * tps, 3 * tps]],
               "and its start, back to the beginning of its media")
        t.clear()
    }
    function center(view, id) {
        var r = view.clipRect(id)
        return t.at(view, r.x + r.width / 2, r.y + r.height / 2)
    }
    function edge(view, id, which, inset) {
        var r = view.clipRect(id)
        return t.at(view, which === "end" ? r.x + r.width - (inset || 3) : r.x + (inset || 3), r.y + r.height / 2)
    }
    function last(view) {
        return view.log[view.log.length - 1]
    }

    // ---- selection --------------------------------------------------------------------------------------
    function selection() {
        var view = make()
        t.eq(view.renderedClips, 5, "all five clips are instantiated")
        var r = view.clipRect("A")
        t.same([r.x, r.y, r.width, r.height], [176, 28 + 4, 200, 44], "clip A geometry comes from ticks and zoom")
        t.same([view.clipRect("B").x, view.clipRect("C").y, view.clipRect("M").y], [176 + 300, 28 + 4 + 48, 28 + 4 + 96], "clips B, C, M are placed by tick and track")
        t.eq(view.clipRect("nope"), null, "unknown clip has no rect")
        t.eq(view.contentWidth, 700 + view.laneWidth / 2, "content width is the last end plus half a lane")
        t.eq(view.clipAt(10, 4 + 10).clip.id, "A", "clipAt finds A")
        t.eq(view.clipAt(250, 14), null, "clipAt finds nothing in a gap")
        t.eq(view.clipAt(10, 4 + 46), null, "clipAt finds nothing between tracks")

        t.click(center(view, "A"))
        t.same(view.selection, ["A"], "click selects")
        t.same(last(view), ["select", ["A"]], "selection signal")
        t.click(center(view, "B"), Qt.ControlModifier)
        t.same(view.selection, ["A", "B"], "Ctrl-click adds")
        t.click(center(view, "C"), Qt.ShiftModifier)
        t.same(view.selection, ["A", "B", "C"], "Shift-click extends")
        t.click(center(view, "B"), Qt.ControlModifier)
        t.same(view.selection, ["A", "C"], "Ctrl-click removes")
        t.click(center(view, "C"))
        t.same(view.selection, ["C"], "plain click replaces")
        var n = view.log.length
        t.click(center(view, "C"))
        t.eq(view.log.length, n, "re-selecting the same clip emits nothing")
        t.click(t.at(view, 700, 330))
        t.same(view.selection, [], "clicking empty lane clears")
        t.drv.mouse(3, center(view, "A").x, center(view, "A").y, 1, 0)
        t.settle()
        view.select(["A", "B"])
        t.same(last(view), ["select", ["A", "B"]], "select() emits")
        view.selectAll()
        t.same(view.selection, ["A", "B", "C", "M", "L"], "selectAll")
        t.clear()
    }

    // ---- moving and snapping ------------------------------------------------------------------------------
    function moves() {
        var view = make()
        var a = center(view, "A")
        t.drag(a, Qt.point(a.x + 50, a.y))
        t.same(view.log.filter(function (e) { return e[0] === "move" }), [["move", "A", "v1", "v1", 0.5 * tps]], "dragging A 50 px at 100 px/s moves it by exactly 0.5 s")
        t.same(view.selection, ["A"], "dragging an unselected clip selects it")
        t.eq(view.busy, false, "drag over")
        t.eq(view.clipRect("A").x, 176, "the model is the host's: the clip springs back until it applies the move")

        view.log = []
        view.select([])
        var c = center(view, "C")
        t.drag(c, Qt.point(c.x + 296, c.y), true)
        t.check(view.busy, "dragging")
        t.eq(view.guideAt, 3 * tps, "the guide shows at the snapped tick while dragging")
        t.release(Qt.point(c.x + 296, c.y))
        t.settle()
        t.same(view.log.filter(function (e) { return e[0] === "move" }), [["move", "C", "o1", "o1", 3 * tps]], "start snaps to the next clip's edge")
        t.eq(view.guideAt, -1, "guide cleared")

        view.log = []
        view.snapping = false
        c = center(view, "C")
        t.drag(c, Qt.point(c.x + 296, c.y))
        t.same(view.log.filter(function (e) { return e[0] === "move" }), [["move", "C", "o1", "o1", 89 * fr]], "without snapping it lands on the nearest frame")
        view.snapping = true

        view.log = []
        c = center(view, "C")
        t.drag(c, Qt.point(c.x, c.y - 48))
        t.same(view.log.filter(function (e) { return e[0] === "move" }), [["move", "C", "o1", "v1", 2 * tps]], "moving to another picture track avoids overlap")

        view.log = []
        var m = center(view, "M")
        t.drag(m, Qt.point(m.x, m.y - 48))
        t.eq(view.log.filter(function (e) { return e[0] === "move" }).length, 0, "an audio clip cannot go to a picture track")

        view.log = []
        var b = center(view, "B")
        t.drag(b, Qt.point(b.x - 1000, b.y))
        var mv = view.log.filter(function (e) { return e[0] === "move" })
        t.same(mv, [["move", "B", "v1", "v1", 2 * tps]], "dragging left stops against the previous clip")

        view.log = []
        var l = center(view, "L")
        t.drag(l, Qt.point(l.x + 100, l.y))
        t.eq(view.log.filter(function (e) { return e[0] === "move" }).length, 0, "a locked track does not move")

        view.log = []
        a = center(view, "A")
        t.drag(a, Qt.point(a.x - 200, a.y))
        t.eq(view.log.filter(function (e) { return e[0] === "move" }).length, 0, "dragging left of zero stays at zero: no change, no signal")

        view.log = []
        view.select(["A", "C"])
        a = center(view, "A")
        t.drag(a, Qt.point(a.x + 80, a.y))
        var group = view.log.filter(function (e) { return e[0] === "move" || e[0] === "moves" })
        t.same(group, [["moves", ["A", "C"], 0.8 * tps]], "a selected group moves together, as one edit")
        t.clear()
    }

    // ---- trimming --------------------------------------------------------------------------------------------
    function trims() {
        var view = make()
        view.select(["B"])
        function trims() { return view.log.filter(function (e) { return e[0] === "trim" }) }
        var e = edge(view, "B", "end")
        t.drag(e, Qt.point(e.x - 50, e.y))
        t.same(trims(), [["trim", "B", "end", 3 * tps, 1.5 * tps]], "trimming the end by 50 px shortens by 0.5 s")

        view.log = []
        var s = edge(view, "B", "start")
        t.drag(s, Qt.point(s.x + 30, s.y))
        t.same(trims(), [["trim", "B", "start", 99 * fr, 5 * tps - 99 * fr]], "trimming the start by 30 px")

        view.log = []
        s = edge(view, "B", "start")
        t.drag(s, Qt.point(s.x - 400, s.y))
        t.same(trims(), [["trim", "B", "start", 2 * tps, 3 * tps]], "the start stops at the previous clip")

        view.log = []
        e = edge(view, "B", "end")
        t.drag(e, Qt.point(e.x - 500, e.y))
        t.same(trims(), [["trim", "B", "end", 3 * tps, fr]], "the end leaves one frame")

        view.log = []
        view.select(["A"])
        s = edge(view, "A", "start")
        t.drag(s, Qt.point(s.x - 50, s.y))
        t.eq(trims().length, 0, "trimming left of the media start changes nothing")

        view.log = []
        e = edge(view, "A", "end")
        t.drag(e, Qt.point(e.x + 700, e.y))
        t.same(trims(), [["trim", "A", "end", 0, 3 * tps]], "the end stops at the next clip (B starts at 3 s; snaps there)")

        view.log = []
        view.select(["L"])
        e = edge(view, "L", "end")
        t.drag(e, Qt.point(e.x - 40, e.y))
        t.eq(trims().length, 0, "a locked clip cannot be trimmed")
        t.clear()
    }

    // ---- split -------------------------------------------------------------------------------------------------
    function splits() {
        var view = make()
        view.playhead = 1 * tps
        view.select(["A"])
        t.eq(view.splitAt(1 * tps), 1, "splitAt reports one clip split")
        t.same(view.log.filter(function (e) { return e[0] === "split" }), [["split", "A", 1 * tps]], "split signal")
        view.log = []
        view.select([])
        t.eq(view.splitAt(1 * tps), 2, "with no selection every spanning, unlocked clip splits (C ends there, L is locked)")
        t.same(view.log.filter(function (e) { return e[0] === "split" }), [["split", "A", 1 * tps], ["split", "M", 1 * tps]], "split signals in track order")
        view.log = []
        t.eq(view.splitAt(0), 0, "no split at a clip edge")
        view.log = []
        view.select(["B"])
        t.eq(view.splitAt(1 * tps), 1, "with a different selected clip, Split targets the clip under the playhead")
        t.same(view.log.filter(function (e) { return e[0] === "split" }), [["split", "A", 1 * tps]],
               "the under-playhead clip is split instead of the selected clip")
        view.select(["A"])
        t.eq(view.splitAt(2 * tps - 1), 0, "no split leaving less than a frame")
        view.log = []
        view.forceActiveFocus()
        t.key(Qt.Key_B, Qt.ControlModifier)
        t.same(view.log.filter(function (e) { return e[0] === "split" }), [["split", "A", 1 * tps]], "Ctrl+B splits at the playhead")
        view.log = []
        view.forceActiveFocus()
        t.key(Qt.Key_S, 0, "s")
        t.eq(view.log.filter(function (e) { return e[0] === "split" }).length, 1, "tps splits too")
        t.clear()
    }

    // A keymap update changes dispatch: the former sequence stops and the new sequence splits.
    function reboundKeys() {
        var view = make()
        view.keySequences = { split: ["Ctrl+G"] }
        view.playhead = 1 * tps
        view.select(["A"])
        view.forceActiveFocus()
        t.key(Qt.Key_B, Qt.ControlModifier, "b")
        t.eq(view.log.filter(function (e) { return e[0] === "split" }).length, 0,
             "the former split key no longer dispatches")
        t.key(Qt.Key_G, Qt.ControlModifier, "g")
        t.same(view.log.filter(function (e) { return e[0] === "split" }),
               [["split", "A", 1 * tps]], "the rebound split key dispatches")
        t.clear()
    }

    // ---- keyboard --------------------------------------------------------------------------------------------------
    function keys() {
        var view = make()
        view.forceActiveFocus()
        function only(kind) { return view.log.filter(function (e) { return e[0] === kind }) }
        t.key(Qt.Key_Right)
        t.same(only("seek"), [["seek", fr]], "Right steps one frame")
        t.key(Qt.Key_Right, Qt.ShiftModifier)
        t.eq(only("seek")[1][1], 10 * fr, "Shift+Right steps ten frames")
        t.key(Qt.Key_Left)
        t.eq(only("seek")[2][1], 0, "Left at zero stays at zero")
        t.key(Qt.Key_End)
        t.eq(only("seek")[3][1], 7 * tps, "End goes to the end of the content")
        t.key(Qt.Key_Home)
        t.eq(only("seek")[4][1], 0, "Home goes to zero")

        view.log = []
        t.key(Qt.Key_A, Qt.ControlModifier)
        t.same(view.selection, ["A", "B", "C", "M", "L"], "Ctrl+A selects all")
        t.key(Qt.Key_Delete)
        t.same(only("delete"), [["delete", ["A", "B", "C", "M", "L"]]], "Delete asks for the selection to be removed")
        t.key(Qt.Key_Escape)
        t.same(view.selection, [], "Esc clears the selection")
        view.log = []
        t.key(Qt.Key_Delete)
        t.eq(only("delete").length, 0, "Delete with no selection does nothing")

        view.playhead = 1 * tps
        view.select(["A"])
        view.log = []
        t.key(Qt.Key_BracketLeft)
        t.same(only("trim"), [["trim", "A", "start", 1 * tps, 1 * tps]], "[ trims the start to the playhead")
        view.log = []
        t.key(Qt.Key_BracketRight)
        t.same(only("trim"), [["trim", "A", "end", 0, 1 * tps]], "] trims the end to the playhead")
        view.log = []
        t.key(Qt.Key_Right, Qt.AltModifier)
        t.same(only("moves"), [["moves", ["A"], fr]], "Alt+Right nudges one frame, and does not snap back")
        view.log = []
        t.key(Qt.Key_Left, Qt.AltModifier | Qt.ShiftModifier)
        t.eq(only("moves").length, 0, "nudging left of zero changes nothing")
        view.log = []
        t.key(Qt.Key_M)
        t.same(only("marker"), [["marker", 1 * tps]], "M asks for a marker at the playhead")

        view.playhead = 0.5 * tps
        view.select([])
        view.log = []
        t.key(Qt.Key_Down)
        t.same(view.selection, ["A"], "Down picks the clip under the playhead")
        t.key(Qt.Key_Down)
        t.same(view.selection, ["C"], "Down again goes to the next track")
        t.key(Qt.Key_Up)
        t.same(view.selection, ["A"], "Up goes back")
        var pps = view.pixelsPerSecond
        t.key(Qt.Key_Plus, 0, "+")
        t.near(view.pixelsPerSecond, pps * 1.25, 1e-9, "+ zooms in")
        t.key(Qt.Key_Minus, 0, "-")
        t.near(view.pixelsPerSecond, pps, 1e-9, "- zooms out")
        t.clear()
    }

    // ---- marquee -----------------------------------------------------------------------------------------------------
    function marquee() {
        var view = make()
        var from = t.at(view, 176 + 550, 28 + 4 + 48 + 22)
        var to = t.at(view, 176 + 50, 28 + 4 + 22)
        t.drag(from, to, true)
        t.check(view._marquee !== null, "marquee rectangle shows")
        t.release(to)
        t.settle()
        t.same(view.selection.slice().sort(), ["A", "B", "C"], "marquee selects the clips it touches")
        t.eq(view._marquee, null, "marquee gone")
        // Shift extends
        view.select(["M"])
        t.drag(from, to, false, Qt.ShiftModifier)
        t.same(view.selection.slice().sort(), ["A", "B", "C", "M"], "Shift marquee extends the selection")
        // starting on a clip drags it instead
        view.select([])
        view.log = []
        var a = center(view, "A")
        t.drag(a, Qt.point(a.x + 20, a.y + 5))
        t.eq(view._marquee, null, "a drag that starts on a clip is not a marquee")
        t.clear()
    }

    // ---- zoom and pan ----------------------------------------------------------------------------------------------------
    function zoomAndPan() {
        var view = make()
        var p = t.at(view, 176 + 300, 200)
        t.drv.wheel(p.x, p.y, 0, 120, Qt.ControlModifier)
        t.settle()
        t.near(view.pixelsPerSecond, 100 * Math.exp(0.5), 1e-6, "Ctrl+wheel zooms")
        t.near((view.scrollX + 300) / view.pixelsPerSecond, 300 / 100, 1e-6, "the time under the pointer stays put")
        t.drv.wheel(p.x, p.y, 0, 120, Qt.ControlModifier | Qt.ShiftModifier)
        view.zoomBy(1e6)
        t.eq(view.pixelsPerSecond, Theme.maxPixelsPerSecond, "zoom is capped")
        view.zoomBy(1e-9)
        t.eq(view.pixelsPerSecond, Theme.minPixelsPerSecond, "zoom floor")
        view.pixelsPerSecond = 100
        view.scrollTo(0, 0)
        t.drv.wheel(p.x, p.y, 0, -120, 0)
        t.settle()
        t.eq(view.scrollX, 120, "plain wheel pans sideways when there is no vertical overflow")
        t.drv.wheel(p.x, p.y, 0, 100000, 0)
        t.settle()
        t.eq(view.scrollX, 0, "pan stops at zero")
        t.drv.wheel(p.x, p.y, 0, -100000, 0)
        t.settle()
        t.eq(view.scrollX, view.maxScrollX, "pan stops at the end")
        view.scrollTo(-5, -5)
        t.same([view.scrollX, view.scrollY], [0, 0], "scrollTo clamps")
        view.zoomToFit()
        t.near(view.pixelsPerSecond, (view.laneWidth - 16) / 7, 1e-9, "zoomToFit fits the content")
        t.eq(view.scrollX, 0, "fit resets scroll")
        view.playhead = 1 * tps
        view.scrollTo(0, 0)
        var headScreenX = view.tickX(view.playhead) - view.scrollX
        view.zoomBy(1.25)
        t.near(view.tickX(view.playhead) - view.scrollX, headScreenX, 1e-9,
               "button zoom keeps an in-view playhead at the same screen position")
        view.tracks = []
        view.duration = 0
        var scale = view.pixelsPerSecond
        view.zoomToFit()
        t.eq(view.pixelsPerSecond, scale, "fitting an empty timeline keeps the scale")
        t.eq(view.canSplitAt(view.playhead), false, "split is unavailable when no clip can be split")
        t.clear()

        var tall = make(1100, 150)
        t.check(tall.maxScrollY > 0, "a short timeline can scroll vertically")
        p = t.at(tall, 400, 100)
        t.drv.wheel(p.x, p.y, 0, -48, 0)
        t.settle()
        t.eq(tall.scrollY, 48, "plain wheel pans vertically when tracks overflow")
        t.clear()

        // follow: the playhead dragged out of view scrolls it back in
        view = make()
        view.playhead = 20 * tps
        t.check(view.scrollX > 0, "follow scrolls to the playhead")
        view.follow = false
        view.scrollTo(0, 0)
        view.playhead = 25 * tps
        t.eq(view.scrollX, 0, "follow off leaves the scroll alone")
        t.clear()
    }

    // ---- ruler, playhead, markers, headers ------------------------------------------------------------------------------
    function ruler() {
        var view = make()
        view.markers = [{ id: "m1", at: 4 * tps, label: "Beat" }]
        view.playhead = 2 * tps
        t.settle()
        t.eq(view.tickX(view.playhead), 200, "playhead x comes from its tick")
        var rp = t.at(view, 176 + 200, 14)
        t.click(rp)
        t.eq(last(view)[0], "seek", "ruler click seeks")
        t.eq(last(view)[1], 2 * tps, "ruler click at 2 s seeks to exactly 2 s")
        t.drag(rp, Qt.point(rp.x + 100, rp.y))
        t.eq(last(view)[1], 3 * tps, "ruler drag ends at 3 s")
        view.log = []
        t.click(t.at(view, 176 + 400, 28 - 10))
        t.same(last(view), ["seek", 4 * tps], "clicking a marker seeks to it")
        view.log = []
        view.scrollTo(100, 0)
        t.click(t.at(view, 176 + 100, 14))
        t.eq(last(view)[1], 2 * tps, "ruler accounts for the scroll")

        // track headers
        view.scrollTo(0, 0)
        view.log = []
        var scan = JSON.parse(t.drv.a11yScan())
        var names = scan.map(function (e) { return e.name })
        t.check(names.indexOf("Lock Main") >= 0 && names.indexOf("Hide Main") >= 0 && names.indexOf("Mute Music") >= 0 && names.indexOf("Solo Music") >= 0 && names.indexOf("Timeline") >= 0,
                "track header controls are named: " + JSON.stringify(names))
        function byName(name) {
            var found = null
            function walk(it) {
                if (found) return
                if (it.name === name && it.visible) { found = it; return }
                for (var i = 0; i < it.children.length; i++) walk(it.children[i])
            }
            walk(view)
            return found
        }
        t.click(t.at(byName("Lock Main")))
        t.same(last(view), ["switch", "v1", "locked", true], "lock switch")
        t.click(t.at(byName("Mute Music")))
        t.same(last(view), ["switch", "a1", "muted", true], "mute switch")
        t.click(t.at(byName("Solo Music")))
        t.same(last(view), ["switch", "a1", "solo", true], "solo switch")
        t.click(t.at(byName("Hide Overlay")))
        t.same(last(view), ["switch", "o1", "hidden", true], "hide switch")
        t.clear()
    }

    // ---- the host applies the signals, the view follows -----------------------------------------------------------------------
    function applied() {
        var view = make()
        var model = tracks()
        var a = center(view, "A")
        t.drag(a, Qt.point(a.x + 50, a.y))
        var ev = view.log.filter(function (e) { return e[0] === "move" })[0]
        model = TimelineMath.applyMove(model, ev[1], ev[3], ev[4])
        view.tracks = model
        t.settle()
        t.eq(view.clipRect("A").x, 176 + 50, "after the host applies the move the clip is drawn there")
        t.same(view.selection, ["A"], "selection survives a model update")

        view.log = []
        view.select(["B"])
        var e = edge(view, "B", "end")
        t.drag(e, Qt.point(e.x - 50, e.y))
        var tr = view.log.filter(function (x) { return x[0] === "trim" })[0]
        model = TimelineMath.applyTrim(model, tr[1], tr[2], tr[3], tr[4])
        view.tracks = model
        t.settle()
        t.eq(view.clipRect("B").width, 150, "after the host applies the trim the clip is shorter")

        view.playhead = 1 * tps
        view.select(["B"])
        view.playhead = 4 * tps
        view.log = []
        view.splitAt(4 * tps)
        var sp = view.log.filter(function (x) { return x[0] === "split" })[0]
        model = TimelineMath.applySplit(model, sp[1], sp[2], "B2")
        view.tracks = model
        t.settle()
        t.eq(view.renderedClips, 6, "split adds a clip")
        t.eq(view.clipRect("B").width + view.clipRect("B2").width, 150, "the two halves add up")
        t.clear()
    }

    // ---- the touch class --------------------------------------------------------------------------------------------------------
    function touchClass() {
        t.setClass("phone")
        t.eq(Theme.trackHeight, 56, "touch track height")
        var view = make(480, 420)
        t.eq(view.headerWidth, 48, "phone header is narrow")
        var r = view.clipRect("A")
        t.same([r.x, r.y, r.width, r.height], [48, 32 + 4, 200, 56], "touch geometry: header 48, ruler 32, tracks 56")
        t.check(Theme.clipHandleWidth >= 20, "wide trim handles on touch")
        var scan = JSON.parse(t.drv.a11yScan())
        var small = scan.filter(function (e) { return e.enabled && (e.width < Theme.hitMinTouch || e.height < Theme.hitMinTouch) })
        t.same(small.map(function (e) { return e.name }), [], "phone timeline controls are all at least 44 px")

        t.tap(center(view, "A"))
        t.same(view.selection, ["A"], "tap selects")
        // an unselected clip does not move on touch: dragging it pans the view
        var b = center(view, "B")
        t.touchDrag(b, Qt.point(b.x - 100, b.y))
        t.check(view.scrollX > 50, "dragging an unselected clip pans: scrollX is " + view.scrollX)
        t.eq(view.log.filter(function (e) { return e[0] === "move" }).length, 0, "and moves nothing")
        view.scrollTo(0, 0)
        t.settle()
        // a selected clip drags
        view.log = []
        var a = center(view, "A")
        t.touchDrag(a, Qt.point(a.x + 50, a.y))
        t.same(view.log.filter(function (e) { return e[0] === "move" }), [["move", "A", "v1", "v1", 0.5 * tps]], "dragging the selected clip moves it by 0.5 s")
        // the trim handle is a full touch target on a wide clip
        var h = t.at(view, view.clipRect("A").x + view.clipRect("A").width - 22, view.clipRect("A").y + 28)
        view.log = []
        t.touchDrag(h, Qt.point(h.x - 50, h.y))
        t.same(view.log.filter(function (e) { return e[0] === "trim" }), [["trim", "A", "end", 0, 1.5 * tps]], "touch trim of the selected clip")
        t.clear()
        t.setClass("desktop")
    }

    // ---- 500 clips -----------------------------------------------------------------------------------------------------------------
    function performance() {
        t.setClass("desktop")
        var data = TimelineMath.fixture(500, 6)
        var t0 = Date.now()
        var view = t.make('TimelineView { x: 0; y: 0; width: 1200; height: 420; pixelsPerSecond: 80 }')
        view.tracks = data
        t.settle()
        var build = Date.now() - t0
        t.drv.report("PERF build 500 clips: " + build + " ms, " + view.renderedClips + " instantiated")
        t.check(build < 4000, "500 clips build in " + build + " ms (budget 4000)")
        t.check(view.renderedClips < 150, "culling keeps " + view.renderedClips + " of 500 clips instantiated")
        t.check(view.renderedClips > 20, "the visible clips exist")

        t0 = Date.now()
        var steps = 40
        for (var i = 0; i < steps; i++) {
            view.scrollTo(i * 200, 0)
            t.settle()
        }
        var scroll = (Date.now() - t0) / steps
        t.drv.report("PERF scroll: " + scroll.toFixed(1) + " ms per step (render included)")
        t.check(scroll < 150, "scrolling averages " + scroll.toFixed(1) + " ms per step (budget 150)")
        t.check(view.renderedClips < 150, "still culled after scrolling: " + view.renderedClips)

        t0 = Date.now()
        for (var z = 0; z < 20; z++) {
            view.zoomBy(z % 2 === 0 ? 1.3 : 0.77)
            t.settle()
        }
        var zoom = (Date.now() - t0) / 20
        t.drv.report("PERF zoom: " + zoom.toFixed(1) + " ms per step")
        t.check(zoom < 250, "zooming averages " + zoom.toFixed(1) + " ms per step (budget 250)")
        var far = view.clipRect("c499")
        t.check(far !== null && far.x > 0, "the last clip is placed")
        t.clear()
    }

    // The clip delegates of a view, by clip id. Walks the item tree: each ClipItem carries a clipId.
    function delegatesById(item, out) {
        out = out || {}
        if (item.clipId !== undefined && item.visible)
            out[String(item.clipId)] = item
        for (var i = 0; i < item.children.length; i++)
            delegatesById(item.children[i], out)
        return out
    }

    function sameDelegates(a, b) {
        var keys = Object.keys(a)
        if (keys.length !== Object.keys(b).length)
            return false
        for (var k = 0; k < keys.length; k++)
            if (b[keys[k]] !== a[keys[k]])
                return false
        return true
    }

    function clipRecord(id, track, start, duration) {
        return { id: id, track: track, kind: "video", name: String(id), start: start, duration: duration, end: start + duration }
    }

    function storeDelta(full, header, rows, clips, removed) {
        return JSON.stringify({ full: full, header: header, captions: full ? [] : null, tracks: rows, clips: clips, removed: removed })
    }

    // A drag tells the host whether linked clips stay behind: with Alt, or while the toggle is off.
    function linkedClips() {
        var view = make()
        var data = tracks()
        data[0].clips[0].link = 7
        data[0].clips[0].out_of_sync = tps / 5
        view.tracks = data
        t.settle()
        var clip = delegatesById(view)["A"]
        t.check(t.texts(clip).indexOf("0.20 s late") >= 0, "a clip out of sync says by how much")
        t.check(clip.Accessible.description.indexOf("out of sync, 0.20 s late") >= 0, "and to a screen reader")
        var alone = []
        view.clipMoved.connect(function () { alone.push(view.alone) })
        function drag(mods) {
            var at = delegatesById(view)["A"].mapToItem(null, 40, Theme.trackHeight / 2)
            t.drag(at, Qt.point(at.x + 90, at.y), false, mods)
        }
        drag(0)
        drag(Qt.AltModifier)
        view.linkedEditing = false
        drag(0)
        t.same(alone, [false, true, true], "Alt and the toggle leave linked clips behind")
        t.clear()
    }

    // A playhead move and a one-clip change keep the clip delegates the view already has.
    function delegates() {
        var store = t.make("TimelineStore {}")
        var header = { duration: 10 * tps, snapping: true, magnet: false, preview_scale: 1, markers: [], teleprompter: {} }
        var rows = [
            { id: 1, kind: "video", index: 0, name: "Main", locked: false, muted: false, hidden: false, solo: false, magnetic: false, clip_ids: [11, 12] },
            { id: 2, kind: "audio", index: 1, name: "Music", locked: false, muted: false, hidden: false, solo: false, magnetic: false, clip_ids: [21] }]
        store.apply(storeDelta(true, header, rows, [clipRecord(11, 1, 0, 2 * tps), clipRecord(12, 1, 3 * tps, 2 * tps), clipRecord(21, 2, 0, 4 * tps)], []))

        var view = make()
        view.tracks = store.current.tracks
        t.settle()
        var before = delegatesById(view)
        t.eq(Object.keys(before).length, 3, "three clips have delegates")

        view.playhead = 4 * tps
        t.settle()
        t.check(sameDelegates(before, delegatesById(view)), "a playhead move creates no clip delegate")

        store.apply(storeDelta(false, null, null, [clipRecord(12, 1, 3 * tps, 3 * tps)], []))
        view.tracks = store.current.tracks
        t.settle()
        var after = delegatesById(view)
        t.check(after["11"] === before["11"] && after["21"] === before["21"], "a one-clip change keeps the other clip delegates")
        t.check(after["12"] === before["12"], "the changed clip keeps its delegate")
        t.eq(after["12"].duration, 3 * tps, "the changed clip shows its new duration")
        t.clear()
    }
}
