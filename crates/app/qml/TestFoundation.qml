import QtQuick
import org.reframe.app

// Tokens, fonts, icons, formatting and the timeline arithmetic: pure checks, no pointer input.
QtObject {
    property var t

    readonly property Image _windowIcon: Image { source: "../assets/brand/icon-256.png" }
    readonly property BrandMark _markSmall: BrandMark { size: 24 }
    readonly property BrandMark _markLarge: BrandMark { size: 128 }

    function run() {
        tokens()
        fonts()
        icons()
        brand()
        classes()
        format()
        timelineMath()
        geometry()
        windowPlace()
        motion()
    }

    function tokens() {
        function contrast(a, b) { return Format.contrast(a, b) }
        var pairs = [
            ["text on panel", Theme.text, Theme.panel, 4.5],
            ["text on ground", Theme.text, Theme.ground, 4.5],
            ["text on raised", Theme.text, Theme.raised, 4.5],
            ["text on field", Theme.text, Theme.field, 4.5],
            ["muted on panel", Theme.muted, Theme.panel, 4.5],
            ["muted on raised", Theme.muted, Theme.raised, 4.5],
            ["muted on field", Theme.muted, Theme.field, 4.5],
            ["accent on ground", Theme.accent, Theme.ground, 4.5],
            ["accent on panel", Theme.accent, Theme.panel, 4.5],
            ["textOnAccent on accent", Theme.textOnAccent, Theme.accent, 4.5],
            ["playhead on field", Theme.playhead, Theme.field, 4.5],
            ["danger on panel", Theme.danger, Theme.panel, 4.5],
            ["success on panel", Theme.success, Theme.panel, 4.5],
            ["text on overlay", Theme.text, Theme.overlay, 4.5],
            ["muted on overlay", Theme.muted, Theme.overlay, 4.5],
            ["accent on overlay", Theme.accent, Theme.overlay, 4.5],
            ["text on clipVideo", Theme.text, Theme.clipVideo, 4.5],
            ["text on clipOverlay", Theme.text, Theme.clipOverlay, 4.5],
            ["text on clipAudio", Theme.text, Theme.clipAudio, 4.5],
            ["outline on panel", Theme.outline, Theme.panel, 3],
            ["outline on field", Theme.outline, Theme.field, 3],
            ["accent on field", Theme.accent, Theme.field, 3]
        ]
        for (var i = 0; i < pairs.length; i++) {
            var p = pairs[i]
            var ratio = contrast(p[1], p[2])
            t.check(ratio >= p[3], "contrast " + p[0] + " is " + ratio.toFixed(2) + ", needs " + p[3])
        }
        // the documented values in DESIGN.md
        t.near(contrast(Theme.text, Theme.panel), 15.0, 0.3, "text on panel matches DESIGN.md")
        t.near(contrast(Theme.accent, Theme.ground), 14.5, 0.3, "accent on ground matches DESIGN.md")
        // the 8 px grid
        var grid = [Theme.gap, Theme.space2, Theme.space4, Theme.space5, Theme.space6, Theme.radius]
        for (var g = 0; g < grid.length; g++)
            t.eq(grid[g] % 8, 0, "8 px grid value " + grid[g])
        t.eq(Theme.radius, 8, "panel radius")
        t.eq(Theme.radiusSmall, 5, "small radius")
        t.eq(Theme.gap, 8, "gap")
        t.eq(Theme.borderWidth, 1, "border")
        t.eq(Theme.row, 32, "row")
        t.eq(Theme.durationFast, Theme.reducedMotion ? 0 : 120, "fast duration")
        t.eq(Theme.durationSlow, Theme.reducedMotion ? 0 : 200, "slow duration")
    }

    function fonts() {
        t.eq(Theme.fontsLoaded, 7, "bundled font files registered")
        var families = Qt.fontFamilies()
        t.check(families.indexOf("Instrument Sans") >= 0, "Instrument Sans is registered")
        t.check(families.indexOf("JetBrains Mono") >= 0, "JetBrains Mono is registered")
        t.eq(Theme.fontFamily, "Instrument Sans", "UI face")
        t.eq(Theme.monoFamily, "JetBrains Mono", "mono face")
    }

    function icons() {
        t.check(Icons.names.length >= 120, "at least 120 icons vendored, have " + Icons.names.length)
        var bad = []
        for (var i = 0; i < Icons.names.length; i++) {
            var name = Icons.names[i]
            var uri = Icons.uri(name, Theme.text)
            if (uri.indexOf("data:image/svg+xml") !== 0 || uri.indexOf("currentColor") >= 0
                    || IconData.svg[name].indexOf("<svg") < 0)
                bad.push(name)
        }
        t.same(bad, [], "every icon resolves to a tinted svg")
        t.eq(Icons.uri("no-such-icon", Theme.text), "", "unknown icon gives an empty uri")
        t.check(!Icons.has("no-such-icon"), "has() is false for unknown names")
        t.check(Icons.uri("play", "#ff0000") !== Icons.uri("play", "#00ff00"), "tint changes the uri")
        var required = ["play", "pause", "scissors", "trash", "undo-2", "redo-2", "layers", "type", "sticker",
                        "wand", "sliders-horizontal", "crop", "rotate-cw", "magnet", "bookmark", "mic",
                        "camera", "download", "upload", "settings", "eye", "lock", "link", "grid-3x3", "gauge",
                        "volume-2", "captions", "funnel", "sparkles", "ratio", "folder", "search", "plus", "minus",
                        "chevron-left", "x", "check", "info", "share-2", "keyboard", "skip-back", "step-forward"]
        for (var r = 0; r < required.length; r++)
            t.check(Icons.has(required[r]), "required icon " + required[r])
    }

    function brand() {
        t.eq(_windowIcon.status, Image.Ready, "the window icon is compiled into the module")
        t.eq(_windowIcon.implicitWidth, 256, "the window icon is 256 px wide")
        t.check(_markSmall.compact && !_markLarge.compact, "the mark uses the small-size cut at 32 px and below")
        t.eq(_markSmall.clips.length, 4, "the mark has four clips")
        t.check(_markLarge.playhead[0] > _markLarge.clips[0][0] + _markLarge.clips[0][2],
                "the playhead clears the end of the first clip")
    }

    function classes() {
        var cases = [[1440, false, "desktop"], [1100, false, "desktop"], [1099, false, "tablet"],
                     [800, false, "tablet"], [799, false, "phone"], [420, false, "phone"],
                     [1000, true, "phone"], [1400, true, "desktop"]]
        for (var i = 0; i < cases.length; i++) {
            LayoutClass.touchPrimary = cases[i][1]
            LayoutClass.windowWidth = cases[i][0]
            t.eq(LayoutClass.name, cases[i][2], "layout class at " + cases[i][0] + (cases[i][1] ? " touch" : ""))
        }
        LayoutClass.touchPrimary = false
        LayoutClass.windowWidth = 1440
        t.eq(Theme.trackHeight, 44, "desktop track height")
        t.eq(Theme.controlHeight, Theme.row, "desktop control height")
        t.eq(Theme.fontSize, 13, "desktop font size")
        LayoutClass.windowWidth = 420
        t.eq(Theme.trackHeight, 56, "phone track height")
        t.eq(Theme.controlHeight, Theme.hitMinTouch, "phone control height")
        t.eq(Theme.fontSize, 15, "phone font size")
        t.check(Theme.hitMinTouch >= 44, "touch hit floor")
        LayoutClass.windowWidth = 1000
        LayoutClass.touchPrimary = true
        t.eq(Theme.trackHeight, 56, "touch tablet keeps touch sizes")
        LayoutClass.touchPrimary = false
        LayoutClass.windowWidth = 1280
    }

    function format() {
        var tps = Format.ticksPerSecond
        t.eq(tps, 705600000, "ticks per second")
        t.eq(Format.ticksPerFrame(30, 1), 23520000, "ticks per frame at 30")
        t.eq(Format.ticksPerFrame(24000, 1001), 29429400, "ticks per frame at 23.976 is exact")
        t.eq(Format.timecode(0, 30, 1), "00:00:00:00", "timecode zero")
        t.eq(Format.timecode(tps, 30, 1), "00:00:01:00", "timecode one second")
        t.eq(Format.timecode(tps * 3661 + 5 * 23520000, 30, 1), "01:01:01:05", "timecode hours")
        t.eq(Format.timecode(-5, 30, 1), "00:00:00:00", "negative timecode clamps")
        t.eq(Format.timecode(NaN, 30, 1), "00:00:00:00", "NaN timecode")
        t.eq(Format.timecode(tps, 0, 1), "00:00:00:00", "zero fps timecode")
        t.eq(Format.timecode(tps, 30000, 1001), "00:00:00:29", "29.97 counts 30 frames per second")
        for (var f = 0; f < 200; f += 7) {
            var ticks = Format.framesToTicks(f, 30, 1)
            t.eq(Format.parseTimecode(Format.timecode(ticks, 30, 1), 30, 1), ticks, "timecode round trip frame " + f)
        }
        t.eq(Format.parseTimecode("1:02", 30, 1), Format.framesToTicks(32, 30, 1), "short timecode parses from the right")
        t.eq(Format.parseTimecode("00:00:00:30", 30, 1), -1, "frame field out of range")
        t.eq(Format.parseTimecode("00:61:00:00", 30, 1), -1, "minute field out of range")
        t.eq(Format.parseTimecode("zz", 30, 1), -1, "garbage timecode")
        t.eq(Format.parseTimecode("", 30, 1), -1, "empty timecode")
        t.eq(Format.parseTimecode("1:2:3:4:5", 30, 1), -1, "too many fields")
        t.eq(Format.duration(65 * tps), "1:05", "duration minutes")
        t.eq(Format.duration(3723 * tps), "1:02:03", "duration hours")
        t.eq(Format.clamp(5, 0, 3), 3, "clamp high")
        t.eq(Format.clamp(-5, 0, 3), 0, "clamp low")
        t.eq(Format.hex(Qt.rgba(1, 0, 0.5, 1)), "#ff0080", "hex")
        t.near(Format.parseHex("#c8f046").r, 200 / 255, 1e-6, "parseHex red")
        t.near(Format.projectColor("#10203080", "red").a, 128 / 255, 1e-6, "the project writes alpha last")
        t.near(Format.projectColor("#10203080", "red").r, 16 / 255, 1e-6, "the project writes red first")
        t.near(Format.projectColor("#10203080 accent", "red").r, 16 / 255, 1e-6, "a role after the colour is not part of it")
        t.eq(Format.hexAlpha(Format.parseHex("#10203080")), "#10203080", "a project colour survives the picker")
        t.near(Format.parseHex("abc").g, 187 / 255, 1e-6, "short hex expands")
        t.check(Format.parseHex("#12") === null && Format.parseHex("nothex") === null, "invalid hex is null")
        t.near(Format.contrast("#ffffff", "#000000"), 21, 0.001, "black/white contrast is 21")
        t.eq(Format.ticksToFrames(tps, 30, 1), 30, "frames in a second")
        t.eq(Format.ticksToFrames(Infinity, 30, 1), 0, "infinite ticks")
        t.eq(Format.told("disk full").charAt(0), "D", "backend errors start with a capital letter")
        t.eq(Format.fileUrl("/a b/50%#1.jpg"), "file:///a%20b/50%25%231.jpg", "a path as a URL")
        t.eq(Format.fileUrl("C:\\x\\y.jpg"), "file:///C:/x/y.jpg", "a Windows path as a URL")
        t.eq(Format.fileUrl("\\\\?\\C:\\x\\y.jpg"), "file:///C:/x/y.jpg", "and a resolved one")
        t.eq(Format.label("color_dodge"), "Colour dodge", "registry colour ids get British labels")
        t.eq(Format.told(""), "", "an empty backend error stays empty")
        t.eq(Format.secondsToTicks(1.5), 1058400000, "seconds to ticks")
    }

    function timelineMath() {
        var M = TimelineMath, tps = Format.ticksPerSecond, fr = M.frame(30, 1)
        t.eq(M.toX(tps, 100), 100, "one second at 100 px/s")
        t.eq(M.toTicks(100, 100), tps, "100 px at 100 px/s")
        t.eq(M.toTicks(10, 0), 0, "zero zoom gives zero")
        t.eq(M.toX(NaN, 100), 0, "NaN ticks")
        t.eq(M.quantize(tps / 2 + 100, fr), tps / 2, "quantize to the frame grid")
        t.eq(M.family("video"), "visual", "video family")
        t.check(M.compatible("overlay", "video") && !M.compatible("audio", "video") && M.compatible("text", "text"), "compatibility")
        // snapping
        var pts = [0, 100, 200, 1000]
        t.eq(M.nearest(95, pts, 10), 100, "nearest within threshold")
        t.eq(M.nearest(150, pts, 10), null, "nothing within threshold")
        t.same(M.snapSpan(95, 500, pts, 10), { start: 100, point: 100 }, "span start snaps")
        t.same(M.snapSpan(502, 500, pts, 10), { start: 500, point: 1000 }, "span end snaps")
        t.same(M.snapSpan(300, 50, pts, 10), { start: 300, point: null }, "span without snap")
        var tracks = M.fixture(6, 2)
        var sp = M.snapPoints(tracks, ["c0"], 77, [{ id: "m", at: 55 }])
        t.check(sp.indexOf(77) >= 0 && sp.indexOf(55) >= 0 && sp.indexOf(0) >= 0, "snap points include playhead, marker, zero")
        var without = M.snapPoints(tracks, ["c0", "c1"], 77, [])
        t.check(without.indexOf(2 * tps) < 0 && without.indexOf(Math.round(2.5 * tps)) >= 0, "excluded clips contribute no edges")
        t.eq(sp.filter(function (v, i) { return sp.indexOf(v) !== i }).length, 0, "snap points are unique")
        // fit
        var clips = [{ id: "a", start: 100, duration: 100 }, { id: "b", start: 300, duration: 100 }]
        t.eq(M.fit(clips, [], 0, 50), 0, "fit in the leading gap")
        t.eq(M.fit(clips, [], 80, 50), 50, "fit slides back before a")
        t.eq(M.fit(clips, [], 210, 50), 210, "fit in the middle gap")
        t.eq(M.fit(clips, [], 150, 100), 200, "fit slides out of a to the nearer gap end")
        t.eq(M.fit(clips, [], 150, 150), 400, "too long for the middle gap goes after b")
        t.eq(M.fit(clips, ["a"], 120, 100), 120, "excluded clip does not block")
        t.eq(M.fit([], [], -50, 100), 0, "never negative")
        // trims
        var track = { clips: [{ id: "p", start: 0, duration: 100 }, { id: "c", start: 150, duration: 100 }, { id: "n", start: 400, duration: 50 }] }
        var c = track.clips[1]
        t.eq(M.trimStart(c, track, 120, 10), 120, "trim start inside the gap")
        t.eq(M.trimStart(c, track, 50, 10), 100, "trim start stops at the neighbour")
        t.eq(M.trimStart(c, track, 300, 10), 240, "trim start leaves a frame")
        t.eq(M.trimEnd(c, track, 300, 10), 300, "trim end inside the gap")
        t.eq(M.trimEnd(c, track, 900, 10), 400, "trim end stops at the next clip")
        t.eq(M.trimEnd(c, track, 100, 10), 160, "trim end leaves a frame")
        var limited = { id: "s", start: 1000, duration: 100, sourceOffset: 40, sourceDuration: 200 }
        var lt = { clips: [limited] }
        t.eq(M.trimStart(limited, lt, 0, 10), 960, "trim start stops where the media begins")
        t.eq(M.trimEnd(limited, lt, 5000, 10), 1160, "trim end stops where the media ends")
        t.check(M.canSplit(c, 200, 10) && !M.canSplit(c, 155, 10) && !M.canSplit(c, 245, 10) && !M.canSplit(c, 150, 10), "canSplit needs a frame each side")
        // edits are pure and exact
        var base = M.fixture(4, 2)
        var snapshot = JSON.stringify(base)
        var moved = M.applyMove(base, "c0", "t1", 12345)
        t.eq(JSON.stringify(base), snapshot, "applyMove does not mutate")
        t.eq(M.find(moved, "c0").track, 1, "clip moved to the other track")
        t.eq(M.find(moved, "c0").clip.start, 12345, "moved start")
        t.eq(M.find(M.applyMove(base, "nope", "t1", 1), "c0").track, 0, "unknown clip is a no-op")
        t.eq(M.find(M.applyMove(base, "c0", "nope", 1), "c0").track, 0, "unknown track is a no-op")
        var withSrc = [{ id: "t", kind: "video", clips: [{ id: "x", start: 1000, duration: 800, sourceOffset: 100 }] }]
        var trimmed = M.applyTrim(withSrc, "x", "start", 1300, 500)
        t.same([trimmed[0].clips[0].start, trimmed[0].clips[0].duration, trimmed[0].clips[0].sourceOffset], [1300, 500, 400], "trim start advances the source offset")
        var split = M.applySplit(withSrc, "x", 1300, "y")
        t.same(split[0].clips.map(function (k) { return [k.id, k.start, k.duration, k.sourceOffset] }),
               [["x", 1000, 300, 100], ["y", 1300, 500, 400]], "split keeps every tick")
        t.eq(M.applyDelete(base, ["c0", "c1"]).reduce(function (n, tr) { return n + tr.clips.length }, 0), 2, "delete")
        t.eq(M.contentEnd(base), M.contentEnd(M.applyMove(base, "c0", "t0", 0)), "contentEnd stable")
        // ruler
        t.eq(M.majorStep(100, 80), 1, "major step at 100 px/s")
        t.eq(M.majorStep(2, 80), 60, "major step zoomed out")
        t.eq(M.majorStep(2400, 80), 0.05, "major step zoomed in")
        t.eq(M.majorStep(0.0001, 80), 3600, "major step is bounded")
        var marks = M.rulerMarks(100, 0, 2 * tps, 80)
        t.eq(marks.filter(function (m) { return m.major }).length, 3, "ruler has a major mark per second")
        t.eq(marks[1].at, Math.round(0.2 * tps), "ruler minor tick")
        t.eq(M.rulerLabel(65 * tps, 5), "1:05", "ruler label minutes")
        t.eq(M.rulerLabel(Math.round(0.5 * tps), 0.5), "0.5s", "ruler label sub-second")
        t.eq(M.rulerLabel(Math.round(0.05 * tps), 0.05), "0.05s", "ruler label frame scale")
        t.check(M.rulerMarks(2400, 0, 3600 * tps, 80).length <= 4000, "ruler marks are bounded")
        // zoom
        var z = M.zoomAround(100, 2, 300, 500, 2, 2400)
        t.eq(z.pps, 200, "zoom doubles")
        t.near((z.scrollX + 300) / z.pps, (500 + 300) / 100, 1e-9, "zoom keeps the anchored time fixed")
        t.eq(M.zoomAround(100, 1000, 0, 0, 2, 2400).pps, 2400, "zoom clamps high")
        t.eq(M.zoomAround(100, 0.0001, 0, 0, 2, 2400).pps, 2, "zoom clamps low")
        t.eq(M.zoomAround(100, 0.5, 300, 0, 2, 2400).scrollX, 0, "scroll never negative")
        t.eq(M.fitPps(10 * tps, 1000, 2, 2400), 100, "fit 10 s into 1000 px")
        t.eq(M.fitPps(0, 1000, 2, 2400), 2, "fit nothing")
        // visibility and marquee
        var big = M.fixture(100, 4)
        var vis = M.visible(big[0], 100, 0, 600)
        t.check(vis.length > 0 && vis.length < big[0].clips.length, "visible culls clips")
        t.check(vis.every(function (k) { return M.toX(M.clipEnd(k), 100) >= 0 && M.toX(k.start, 100) <= 600 }), "visible clips intersect the window")
        var ids = M.inRect(big, 100, 48, 44, 0, 0, 260, 50)
        t.same(ids.slice().sort(), ["c0", "c1", "c4", "c5"], "marquee helper returns the clips it touches")
        t.eq(M.inRect(big, 100, 48, 44, 0, 45, 10, 47).length, 0, "marquee between tracks selects nothing")
        t.eq(M.fixture(500, 6).reduce(function (n, tr) { return n + tr.clips.length }, 0), 500, "fixture size")
    }

    function geometry() {
        var G = GeometryMath
        t.near(G.angleDeg(0, 0, 1, 0), 0, 1e-9, "angle right")
        t.near(G.angleDeg(0, 0, 0, 1), 90, 1e-9, "angle down")
        t.eq(G.turn(170, -170), 20, "turn across the seam")
        t.eq(G.turn(-170, 170), -20, "turn back across the seam")
        t.eq(G.turn(0, 180), 180, "half turn")
        t.eq(G.dist(0, 0, 3, 4), 5, "distance")
        t.eq(G.ratio(0, 5), 1, "ratio from zero is neutral")
        t.eq(G.ratio(2, 3), 1.5, "ratio")
        t.eq(G.clamp(9, 0, 3), 3, "clamp")
    }

    function windowPlace() {
        var W = WindowPlace, desk = { x: 0, y: 0, width: 2560, height: 1400 }, deck = { x: 0, y: 0, width: 1280, height: 760 }
        t.same(W.first(desk), { width: 1440, height: 900, maximized: false }, "a first start on a large screen")
        t.same(W.first(deck), { width: 1280, height: 760, maximized: true }, "on a small one the window fills it")
        t.same(W.first({ x: 0, y: 0, width: 1440, height: 900 }), { width: 1440, height: 900, maximized: false }, "a screen of just that size has room for it")
        t.eq(W.restored("", [desk], 360, 480), null, "nothing is known at the first start")
        t.eq(W.restored("{broken", [desk], 360, 480), null, "a broken entry is no place")
        var place = JSON.stringify({ x: 2700, y: 100, width: 1200, height: 800, maximized: false })
        var second = { x: 2560, y: 0, width: 1920, height: 1080 }
        t.same(W.restored(place, [desk, second], 360, 480), { width: 1200, height: 800, maximized: false, x: 2700, y: 100 }, "a later start has the last place")
        t.eq(W.restored(place, [desk], 360, 480), null, "unless its screen is gone")
        var large = JSON.stringify({ x: 0, y: 0, width: 2000, height: 1300, maximized: true })
        t.same(W.restored(large, [deck], 360, 480), { width: 1280, height: 760, maximized: true, x: 0, y: 0 }, "a smaller screen makes the window smaller")
    }

    function motion() {
        Theme.forceReducedMotion = true
        t.eq(Theme.durationFast + Theme.durationMed + Theme.durationSlow, 0, "reduced motion zeroes every duration")
        Theme.forceReducedMotion = false
        t.check(Theme.reducedMotion || Theme.durationFast === 120, "motion durations when not reduced")
    }
}
