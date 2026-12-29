import QtQuick
import QtQuick.Controls


// The timeline: ruler, track headers, tracks of clips, playhead, snap guide, markers, zoom, pan and
// marquee selection. It draws from the numbers it is given and reports edits as signals with
// integer tick values; the host applies them to the project and feeds the new `tracks` back.
// (The self-test asserts the emitted numbers.)
//
// Properties
//   tracks            [{id, kind, name, locked, muted, hidden, solo, clips: [{id, start, duration,
//                     label, kind?, sourceOffset?, sourceDuration?, waveform?, thumb?}]}]; see TimelineMath.
//   markers           [{id, at, label}]
//   captions          [{id, clip, lane, language, start, end, text}] in ticks; a thin lane for each `lane`,
//                     over the tracks. selectedCaption is the `captionKey` of the chosen one
//   pixelsPerSecond   zoom; scrollX / scrollY pan in px; playhead and duration in ticks
//   fpsNum, fpsDen    the frame grid every drag lands on
//   snapping          snap edges to clip edges, markers, the playhead and 0 within Theme.snapThreshold px
//   selection         selected clip ids (writable; changes made by the user also emit selectionEdited)
//   follow            keep the playhead inside the view while it moves
// Signals (all times are integer ticks)
//   clipMoved(clipId, fromTrackId, toTrackId, start)       a drag of one clip ended on a different place
//   clipsMoved(ids, delta)                                 a drag or nudge of several clips
//   clipTrimmed(clipId, edge, start, duration)             edge "start" | "end"
//   clipsSplit(ids, at)                                    Ctrl/Cmd+B or S at the playhead
//   clipMenuRequested(clipId, x, y)                        right click or long press (window coordinates)
//   trackReordered(trackId, step)   trackRemoveRequested(trackId)   markerMenuRequested(id, x, y)
//   selectionEdited(ids)   deleteRequested(ids)   clipOpened(clipId)
//   captionOpened(id, clip, lane, start)   captionTimesEdited(id, clip, start, end)
//   seekRequested(ticks)    markerRequested(ticks)   trackSwitched(trackId, prop, value)
// Pointer: click selects (Shift extends, Ctrl/Cmd toggles); drag a clip to move, drag its edges to
//   trim, drag on empty lane for a marquee; the ruler seeks; Ctrl+wheel or pinch zooms about the
//   pointer; wheel and touch drag pan. Touch moves/trims only the selected clip.
// Keys: the commands come from `keySequences` (Left/Right step a frame, Shift: 10, Home/End,
//   [ and ] trim to the playhead, split, Delete, Ctrl+A, M, + and -, Alt+Left/Right nudge);
//   Up/Down pick the clip under the playhead on the track above/below and Esc clears the
//   selection (fixed navigation, not commands).
FocusScope {
    id: root
    // Time runs from left to right in every language.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property var tracks: []
    property var captions: []
    property var markers: []
    property real pixelsPerSecond: 80
    property real scrollX: 0
    property real scrollY: 0
    property real playhead: 0
    property real duration: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property bool snapping: true
    property bool follow: true
    // the keymap the keys below dispatch against (id -> sequences, the `shortcuts` snapshot's
    // bindings; the defaults are the session's)
    property var keySequences: ({
        prev_frame: ["Left"], next_frame: ["Right"],
        jump_back: ["Shift+Left"], jump_forward: ["Shift+Right"],
        start: ["Home"], end: ["End"],
        split: ["Ctrl+B", "S"], trim_start: ["BracketLeft"], trim_end: ["BracketRight"],
        delete: ["Delete", "Backspace"], select_all: ["Ctrl+A"], marker: ["M"],
        zoom_in: ["Plus", "Equal"], zoom_out: ["Minus"],
        nudge_back: ["Alt+Left", "Alt+Shift+Left"], nudge_forward: ["Alt+Right", "Alt+Shift+Right"]
    })
    property var selection: []
    property string selectedCaption: "" // its `captionKey`
    property var marked: [] // clips that carry the mark of the agent's last turn
    property string name: qsTr("Timeline")

    // [{lane, language, cues: [{cue, overlaps}]}], the first language next to the main track's pictures
    readonly property var captionLanes: {
        var byLane = ({})
        for (var i = 0; i < captions.length; i++) {
            var cue = captions[i]
            if (byLane[cue.lane] === undefined)
                byLane[cue.lane] = { lane: cue.lane, language: "", cues: [] }
            byLane[cue.lane].language = byLane[cue.lane].language || cue.language || ""
            byLane[cue.lane].cues.push({ cue: cue, overlaps: false })
        }
        var lanes = Object.keys(byLane).map(function (key) { return byLane[key] })
        lanes.sort(function (a, b) { return b.lane - a.lane })
        for (var l = 0; l < lanes.length; l++) {
            var cues = lanes[l].cues, last = null // the one that ends last so far
            cues.sort(function (a, b) { return a.cue.start - b.cue.start })
            for (var c = 0; c < cues.length; c++) {
                if (last !== null && cues[c].cue.start < last.cue.end)
                    cues[c].overlaps = last.overlaps = true
                if (last === null || cues[c].cue.end > last.cue.end)
                    last = cues[c]
            }
        }
        return lanes
    }
    readonly property var _noCaption: ({ row: 0, overlaps: false, cue: { id: "", clip: null, lane: 0, start: 0, end: 0, text: "" } })
    readonly property real headerWidth: Theme.trackHeaderWidth
    readonly property real laneWidth: Math.max(0, width - headerWidth)
    readonly property real laneHeight: Math.max(0, height - Theme.rulerHeight)
    readonly property real trackPitch: Theme.trackHeight + Theme.trackGap
    readonly property real captionLaneHeight: Theme.touch ? Theme.hitMinTouch : Theme.controlCompact
    readonly property real captionPitch: captionLaneHeight + Theme.trackGap
    readonly property real trackOffset: captionLanes.length * captionPitch
    readonly property real frameTicks: TimelineMath.frame(fpsNum, fpsDen)
    readonly property real contentWidth: TimelineMath.toX(Math.max(duration, TimelineMath.contentEnd(tracks)),
                                                          pixelsPerSecond) + laneWidth / 2
    readonly property real contentHeight: trackOffset + tracks.length * trackPitch + Theme.trackGap
    readonly property real maxScrollX: Math.max(0, contentWidth - laneWidth)
    readonly property real maxScrollY: Math.max(0, contentHeight - laneHeight)
    readonly property bool busy: _drag !== null
    // true when no track holds a clip: the timeline shows its drop hint
    readonly property bool empty: {
        for (var t = 0; t < tracks.length; t++)
            if (tracks[t].clips.length > 0)
                return false
        return true
    }
    // how many ClipItems exist right now (culling keeps this far below the clip count)
    readonly property int renderedClips: lane.items.length
    // Linked and grouped clips are edited together, unless this is off. Alt turns it over for a drag.
    property bool linkedEditing: true
    property bool _alt: false
    readonly property bool alone: linkedEditing ? _alt : !_alt
    // the tick a drag snapped to, or -1 when it did not snap (the guide line shows at it)
    readonly property real guideAt: _drag !== null ? _drag.guide : -1
    readonly property var _noTrack: ({ id: "", kind: "overlay", name: "", clips: [] })
    readonly property var _noItem: ({ ti: 0, clip: { id: "", start: 0, duration: 0 } })
    property var _drag: null
    property var _marquee: null

    signal clipMoved(string clipId, string fromTrackId, string toTrackId, real start)
    signal clipTrimmed(string clipId, string edge, real start, real duration)
    signal clipsMoved(var ids, real delta)
    signal clipsSplit(var ids, real at)
    signal clipMenuRequested(string clipId, real x, real y)
    signal trackReordered(string trackId, int step)
    signal trackRemoveRequested(string trackId)
    signal markerMenuRequested(string id, real x, real y)
    signal rangeMenuRequested(real from, real to, real x, real y)
    signal selectionEdited(var ids)
    signal deleteRequested(var ids)
    signal clipOpened(string clipId)
    signal captionOpened(string id, var clip, int lane, real start)
    signal captionTimesEdited(string id, var clip, real start, real end)
    signal seekRequested(real ticks)
    signal markerRequested(real ticks)
    signal trackSwitched(string trackId, string prop, bool value)

    activeFocusOnTab: true
    clip: true
    Accessible.role: Accessible.List
    Accessible.name: name
    Accessible.description: qsTr("%1 tracks and %2 caption languages").arg(tracks.length).arg(captionLanes.length)

    // ---- coordinates ------------------------------------------------------------------------
    function tickX(ticks) {
        return TimelineMath.toX(ticks, pixelsPerSecond)
    }
    function captionKey(cue) {
        return String(cue.id) + ":" + cue.clip
    }
    function _shownCaption(cue) {
        return _drag !== null && _drag.type === "caption" && _drag.key === captionKey(cue) ? _drag : cue
    }
    function openCaption(cue) {
        forceActiveFocus()
        selectedCaption = captionKey(cue)
        captionOpened(String(cue.id), cue.clip, cue.lane, cue.start)
    }
    // Where a clip's rectangle is in the timeline's own coordinates, or null.
    function clipRect(clipId) {
        var hit = TimelineMath.find(tracks, clipId)
        if (!hit)
            return null
        return Qt.rect(headerWidth + tickX(hit.clip.start) - scrollX,
                       Theme.rulerHeight + trackOffset + Theme.trackGap + hit.track * trackPitch - scrollY,
                       tickX(hit.clip.duration), Theme.trackHeight)
    }
    function _contentPoint(x, y) {
        return Qt.point(x + scrollX, y + scrollY)
    }
    // The {track, index, clip} under a point of the lane's content, or null.
    function clipAt(cx, cy) {
        var trackY = cy - trackOffset - Theme.trackGap
        var row = Math.floor(trackY / trackPitch)
        var inRow = trackY - row * trackPitch
        if (row < 0 || row >= tracks.length || inRow > Theme.trackHeight)
            return null
        var clips = tracks[row].clips
        for (var i = 0; i < clips.length; i++) {
            var x0 = tickX(clips[i].start), x1 = tickX(clips[i].start + clips[i].duration)
            if (cx >= x0 && cx <= x1)
                return { track: row, index: i, clip: clips[i] }
        }
        return null
    }

    // Frame-quantized target for a media drop; an empty track id lets Rust choose its default.
    function dropAt(x, y, kind) {
        if (x < headerWidth || y < Theme.rulerHeight || x > width || y > height)
            return null
        var row = Math.floor((y - Theme.rulerHeight + scrollY - trackOffset - Theme.trackGap) / trackPitch)
        var start = Math.max(0, TimelineMath.quantize(
            TimelineMath.toTicks(x - headerWidth + scrollX, pixelsPerSecond), frameTicks))
        if (row < 0 || row >= tracks.length)
            return { track: "", start: start }
        var track = tracks[row]
        return { track: TimelineMath.compatible(kind, track.kind) ? track.id : "", start: start }
    }
    // Captions snap to what clips snap to: cuts, markers, the playhead and 0. `part` is "move", "start" or "end".
    function _beginCaption(cue, part) {
        _drag = { type: "caption", key: captionKey(cue), part: part, id: String(cue.id), clip: cue.clip, guide: -1,
                  start0: cue.start, end0: cue.end, start: cue.start, end: cue.end,
                  points: TimelineMath.snapPoints(tracks, [], playhead, markers) }
    }
    function _captionBy(part, dx) {
        var d = _drag
        if (d === null || d.type !== "caption" || d.part !== part)
            return
        var length = d.end0 - d.start0, guide = -1
        var at = TimelineMath.quantize((part === "end" ? d.end0 : d.start0) + TimelineMath.toTicks(dx, pixelsPerSecond), frameTicks)
        if (snapping) {
            var point = null
            if (part === "move") {
                var snap = TimelineMath.snapSpan(at, length, d.points, _threshold())
                at = snap.start
                point = snap.point
            } else {
                point = TimelineMath.nearest(at, d.points, _threshold())
                at = point === null ? at : point
            }
            guide = point === null ? -1 : point
        }
        var allowed = part === "end" ? Math.max(at, d.start0 + frameTicks)
                    : part === "start" ? Format.clamp(at, 0, Math.max(0, d.end0 - frameTicks)) : Math.max(0, at)
        _drag = Object.assign({}, d, { start: part === "end" ? d.start0 : allowed,
                                       end: part === "end" ? allowed : part === "start" ? d.end0 : allowed + length,
                                       guide: allowed === at ? guide : -1 })
    }
    function _endCaption() {
        var d = _drag
        _drag = null
        if (d !== null && d.type === "caption" && (d.start !== d.start0 || d.end !== d.end0))
            captionTimesEdited(d.id, d.clip, d.start, d.end)
    }

    // ---- scroll and zoom ----------------------------------------------------------------------
    function scrollTo(x, y) {
        scrollX = Format.clamp(x, 0, maxScrollX)
        scrollY = Format.clamp(y, 0, maxScrollY)
    }
    function zoomBy(factor, anchorX) {
        var anchor = anchorX
        if (anchor === undefined) {
            var headX = tickX(playhead) - scrollX
            anchor = headX >= 0 && headX <= laneWidth ? headX : laneWidth / 2
        }
        var z = TimelineMath.zoomAround(pixelsPerSecond, factor, anchor,
                                        scrollX, Theme.minPixelsPerSecond, Theme.maxPixelsPerSecond)
        pixelsPerSecond = z.pps
        scrollX = Math.min(z.scrollX, Math.max(0, TimelineMath.toX(Math.max(duration, TimelineMath.contentEnd(tracks)), z.pps)
                                                  + laneWidth / 2 - laneWidth))
    }
    function zoomToFit() {
        var end = Math.max(duration, TimelineMath.contentEnd(tracks))
        scrollX = 0
        // with nothing to fit the scale stays: at the smallest one the first clip would be a sliver
        if (end > 0)
            pixelsPerSecond = TimelineMath.fitPps(end, laneWidth - Theme.space4, Theme.minPixelsPerSecond, Theme.maxPixelsPerSecond)
    }
    function revealPlayhead() {
        var x = tickX(playhead)
        if (x < scrollX || x > scrollX + laneWidth)
            scrollX = Format.clamp(x - laneWidth * 0.2, 0, maxScrollX)
    }
    onPlayheadChanged: if (follow && !busy && laneWidth > 0) revealPlayhead()
    onMaxScrollXChanged: if (scrollX > maxScrollX) scrollX = maxScrollX
    onMaxScrollYChanged: if (scrollY > maxScrollY) scrollY = maxScrollY

    // ---- selection ------------------------------------------------------------------------------
    function _sameIds(a, b) {
        if (a.length !== b.length)
            return false
        for (var i = 0; i < a.length; i++)
            if (a[i] !== b[i])
                return false
        return true
    }
    function select(ids) {
        if (_sameIds(selection, ids))
            return
        selection = ids
        selectionEdited(ids)
    }
    function selectAll() {
        var ids = []
        for (var t = 0; t < tracks.length; t++)
            for (var c = 0; c < tracks[t].clips.length; c++)
                ids.push(tracks[t].clips[c].id)
        select(ids)
    }
    function _tapClip(clipId, mode) {
        forceActiveFocus()
        var at = selection.indexOf(clipId)
        if (mode === "toggle")
            select(at >= 0 ? selection.filter(function (i) { return i !== clipId }) : selection.concat([clipId]))
        else if (mode === "extend")
            select(at >= 0 ? selection : selection.concat([clipId]))
        else
            select([clipId])
    }

    // ---- edits ---------------------------------------------------------------------------------
    function _threshold() {
        return Theme.snapThreshold / pixelsPerSecond * TimelineMath.tps
    }
    function _isLocked(trackIndex) {
        return tracks[trackIndex].locked === true
    }
    // The nearest track to `want` (moving toward `home`) that takes this clip kind.
    function _acceptingTrack(kind, want, home) {
        var step = want >= home ? -1 : 1
        for (var t = want; t !== home + step; t += step)
            if (t >= 0 && t < tracks.length && !_isLocked(t) && TimelineMath.compatible(kind, tracks[t].kind))
                return t
        return home
    }

    function _beginMove(clipId) {
        var hit = TimelineMath.find(tracks, clipId)
        if (!hit || _isLocked(hit.track))
            return
        if (selection.indexOf(clipId) < 0)
            select([clipId])
        var ids = selection.slice()
        _drag = { type: "move", lead: clipId, ids: ids, home: hit.track, to: hit.track,
                  start0: hit.clip.start, start: hit.clip.start, delta: 0, guide: -1,
                  duration: hit.clip.duration, kind: hit.clip.kind || tracks[hit.track].kind,
                  points: TimelineMath.snapPoints(tracks, ids, playhead, markers) }
    }
    function _moveBy(dx, dy) {
        if (!_drag || _drag.type !== "move")
            return
        var d = _drag
        var proposed = TimelineMath.quantize(d.start0 + TimelineMath.toTicks(dx, pixelsPerSecond), frameTicks)
        var guide = -1
        if (snapping) {
            var s = TimelineMath.snapSpan(proposed, d.duration, d.points, _threshold())
            proposed = s.start
            guide = s.point === null ? -1 : s.point
        }
        proposed = Math.max(0, proposed)
        var single = d.ids.length === 1
        var to = d.home
        if (single)
            to = _acceptingTrack(d.kind, Format.clamp(d.home + Math.round(dy / trackPitch), 0, tracks.length - 1), d.home)
        var start = d.start, delta = d.delta, drop = -1
        if (tracks[to].magnetic === true) {
            // the clip follows the pointer; the guide shows the cut it will go to
            start = proposed
            delta = proposed - d.start0
            if (single) {
                drop = TimelineMath.insertion(tracks[to].clips, d.ids, proposed, d.duration, to === d.home ? d.start0 : null)
                guide = drop
            }
        } else if (single) {
            var fitted = TimelineMath.fit(tracks[to].clips, d.ids, proposed, d.duration)
            if (fitted !== proposed)
                guide = -1
            start = fitted
            delta = start - d.start0
        } else if (_groupFits(d.ids, proposed - d.start0)) {
            delta = proposed - d.start0
            start = proposed
        } else {
            guide = -1
        }
        _drag = Object.assign({}, d, { to: to, start: start, delta: delta, guide: guide, drop: drop })
    }
    function _groupFits(ids, delta) {
        for (var i = 0; i < ids.length; i++) {
            var hit = TimelineMath.find(tracks, ids[i])
            if (!hit || _isLocked(hit.track))
                return false
            if (tracks[hit.track].magnetic === true)
                continue
            var s = hit.clip.start + delta
            if (s < 0 || TimelineMath.fit(tracks[hit.track].clips, ids, s, hit.clip.duration) !== s)
                return false
        }
        return true
    }
    function _endMove() {
        var d = _drag
        _drag = null
        if (!d || d.type !== "move" || d.drop === undefined)
            return
        if (d.ids.length > 1) {
            if (d.delta !== 0)
                clipsMoved(d.ids, d.delta)
            return
        }
        var hit = TimelineMath.find(tracks, d.lead)
        if (!hit)
            return
        // a cut at either end of the clip itself leaves it where it is
        var same = d.drop === hit.clip.start || d.drop === hit.clip.start + hit.clip.duration
        if (d.drop >= 0 ? (d.to !== hit.track || !same) : (d.to !== hit.track || d.start !== hit.clip.start))
            clipMoved(hit.clip.id, tracks[hit.track].id, tracks[d.to].id, d.drop >= 0 ? d.drop : d.start)
    }

    function _beginTrim(clipId, edge) {
        var hit = TimelineMath.find(tracks, clipId)
        if (!hit || _isLocked(hit.track))
            return
        if (selection.indexOf(clipId) < 0)
            select([clipId])
        _drag = { type: "trim", edge: edge, lead: clipId, home: hit.track, guide: -1,
                  start0: hit.clip.start, end0: hit.clip.start + hit.clip.duration,
                  start: hit.clip.start, duration: hit.clip.duration,
                  points: TimelineMath.snapPoints(tracks, [clipId], playhead, markers) }
    }
    function _trimBy(edge, dx) {
        if (!_drag || _drag.type !== "trim" || _drag.edge !== edge)
            return
        var d = _drag
        var hit = TimelineMath.find(tracks, d.lead)
        if (!hit)
            return
        var base = edge === "start" ? d.start0 : d.end0
        var proposed = TimelineMath.quantize(base + TimelineMath.toTicks(dx, pixelsPerSecond), frameTicks)
        var guide = -1
        if (snapping) {
            var p = TimelineMath.nearest(proposed, d.points, _threshold())
            if (p !== null) {
                proposed = p
                guide = p
            }
        }
        var clip = hit.clip
        var track = tracks[hit.track]
        var start = d.start, duration = d.duration
        if (edge === "start") {
            start = TimelineMath.trimStart(clip, track, proposed, frameTicks)
            duration = d.end0 - start
        } else {
            duration = TimelineMath.trimEnd(clip, track, proposed, frameTicks) - d.start0
        }
        if ((edge === "start" ? start : start + duration) !== proposed)
            guide = -1
        _drag = Object.assign({}, d, { start: start, duration: duration, guide: guide })
    }
    function _endTrim(edge) {
        var d = _drag
        _drag = null
        if (!d || d.type !== "trim" || d.edge !== edge)
            return
        if (d.start !== d.start0 || d.start + d.duration !== d.end0)
            clipTrimmed(d.lead, edge, d.start, d.duration)
    }

    function canSplitAt(at) {
        var selectedUnder = false
        for (var i = 0; i < selection.length; i++) {
            var hit = TimelineMath.find(tracks, selection[i])
            if (hit && !_isLocked(hit.track) && at >= hit.clip.start && at < hit.clip.start + hit.clip.duration) {
                selectedUnder = true
                if (TimelineMath.canSplit(hit.clip, at, frameTicks))
                    return true
            }
        }
        if (selectedUnder)
            return false
        for (var t = 0; t < tracks.length; t++)
            if (!_isLocked(t))
                for (var c = 0; c < tracks[t].clips.length; c++)
                    if (TimelineMath.canSplit(tracks[t].clips[c], at, frameTicks))
                        return true
        return false
    }
    // Splits selected clips that span `at`; if none is under it, split the first clip under the
    // playhead instead. With no selection all eligible clips are split.
    function splitAt(at) {
        var selectedAt = []
        var under = []
        var selectedUnder = false
        for (var t = 0; t < tracks.length; t++) {
            if (_isLocked(t))
                continue
            for (var c = 0; c < tracks[t].clips.length; c++) {
                var clip = tracks[t].clips[c]
                var selected = selection.indexOf(clip.id) >= 0
                if (selected && at >= clip.start && at < clip.start + clip.duration)
                    selectedUnder = true
                if (!TimelineMath.canSplit(clip, at, frameTicks))
                    continue
                under.push(clip.id)
                if (selected)
                    selectedAt.push(clip.id)
            }
        }
        var ids = selection.length === 0 ? under
                : selectedUnder ? selectedAt : (under.length > 0 ? [under[0]] : [])
        if (ids.length > 0)
            clipsSplit(ids, at)
        return ids.length
    }
    function trimToPlayhead(edge) {
        var n = 0
        for (var i = 0; i < selection.length; i++) {
            var hit = TimelineMath.find(tracks, selection[i])
            if (!hit || _isLocked(hit.track) || !TimelineMath.canSplit(hit.clip, playhead, frameTicks))
                continue
            var end = hit.clip.start + hit.clip.duration
            if (edge === "start")
                clipTrimmed(hit.clip.id, "start", playhead, end - playhead)
            else
                clipTrimmed(hit.clip.id, "end", hit.clip.start, playhead - hit.clip.start)
            n++
        }
        return n
    }
    function nudge(frames) {
        // clips on a packed track have no room to be nudged into
        var ids = selection.filter(function (id) {
            var hit = TimelineMath.find(tracks, id)
            return hit !== null && !_isLocked(hit.track) && tracks[hit.track].magnetic !== true
        })
        var delta = frames * frameTicks
        if (ids.length === 1) {
            var hit = TimelineMath.find(tracks, ids[0])
            var s = Math.max(0, hit.clip.start + delta)
            if (s !== hit.clip.start && TimelineMath.fit(tracks[hit.track].clips, ids, s, hit.clip.duration) === s)
                clipsMoved(ids, s - hit.clip.start) // not `clipMoved`, which snaps back to where it was
        } else if (ids.length > 1 && _groupFits(ids, delta)) {
            clipsMoved(ids, delta)
        }
    }
    function _stepTrack(dir) {
        var hit = selection.length > 0 ? TimelineMath.find(tracks, selection[0]) : null
        var from = hit ? hit.track : (dir > 0 ? -1 : tracks.length)
        for (var t = from + dir; t >= 0 && t < tracks.length; t += dir) {
            for (var c = 0; c < tracks[t].clips.length; c++) {
                var clip = tracks[t].clips[c]
                if (playhead >= clip.start && playhead < clip.start + clip.duration) {
                    select([clip.id])
                    return
                }
            }
        }
    }
    function _seek(ticks) {
        seekRequested(Math.max(0, TimelineMath.quantize(ticks, frameTicks)))
    }

    // Every command key comes from `keySequences`; the shell and focused timeline share dispatch.
    function dispatchKey(key, modifiers) {
        var id = KeyMatch.action(keySequences, key, modifiers)
        var big = (modifiers & Qt.ShiftModifier) !== 0
        if (id === "prev_frame")
            _seek(playhead - frameTicks)
        else if (id === "next_frame")
            _seek(playhead + frameTicks)
        else if (id === "jump_back")
            _seek(playhead - 10 * frameTicks)
        else if (id === "jump_forward")
            _seek(playhead + 10 * frameTicks)
        else if (id === "start")
            _seek(0)
        else if (id === "end")
            _seek(TimelineMath.contentEnd(tracks))
        else if (id === "trim_start")
            trimToPlayhead("start")
        else if (id === "trim_end")
            trimToPlayhead("end")
        else if (id === "split")
            splitAt(playhead)
        else if (id === "delete") {
            if (selection.length > 0)
                deleteRequested(selection.slice())
        } else if (id === "select_all")
            selectAll()
        else if (id === "marker")
            markerRequested(TimelineMath.quantize(playhead, frameTicks))
        else if (id === "zoom_in")
            zoomBy(1.25)
        else if (id === "zoom_out")
            zoomBy(0.8)
        else if (id === "nudge_back")
            nudge(big ? -10 : -1)
        else if (id === "nudge_forward")
            nudge(big ? 10 : 1)
        else if (key === Qt.Key_Menu && selection.length > 0) {
            var box = clipRect(selection[0])
            var at = box ? mapToItem(null, box.x, box.y + box.height) : mapToItem(null, headerWidth, 0)
            clipMenuRequested(selection[0], at.x, at.y)
        } else if (key === Qt.Key_Up)
            _stepTrack(-1)
        else if (key === Qt.Key_Down)
            _stepTrack(1)
        else if (key === Qt.Key_Escape)
            select([])
        else
            return false
        return true
    }
    Keys.onPressed: event => event.accepted = root.dispatchKey(event.key, event.modifiers)

    // ---- view ------------------------------------------------------------------------------------
    Rectangle {
        anchors.fill: parent
        color: Theme.panel
    }

    // clips and track lanes
    Item {
        id: lane
        x: root.headerWidth
        y: Theme.rulerHeight
        width: root.laneWidth
        height: root.laneHeight
        clip: true

        readonly property int page: width > 0 ? Math.floor(root.scrollX / width) : 0
        // The clips to instantiate: those within one lane-width either side of the visible page, so
        // scrolling re-creates delegates only when a page boundary is crossed.
        readonly property var items: {
            var out = []
            if (width <= 0)
                return out
            var lo = (page - 1) * width, hi = (page + 2) * width
            for (var t = 0; t < root.tracks.length; t++) {
                var vis = TimelineMath.visible(root.tracks[t], root.pixelsPerSecond, lo, hi)
                for (var i = 0; i < vis.length; i++)
                    out.push({ ti: t, clip: vis[i] })
            }
            return out
        }

        readonly property var captionItems: {
            var out = [], lo = (page - 1) * width, hi = (page + 2) * width
            for (var l = 0; width > 0 && l < root.captionLanes.length; l++) {
                var cues = root.captionLanes[l].cues
                for (var i = 0; i < cues.length; i++)
                    if (root.tickX(cues[i].cue.end) >= lo && root.tickX(cues[i].cue.start) <= hi)
                        out.push({ row: l, cue: cues[i].cue, overlaps: cues[i].overlaps })
            }
            return out
        }
        property int captionRows: 0
        onCaptionItemsChanged: captionRows = root.captions.length === 0 ? 0 : Math.max(captionRows, captionItems.length)
        property int rows: 0
        onItemsChanged: rows = root.empty ? 0 : Math.max(rows, items.length)

        Item {
            id: content
            x: -root.scrollX
            y: -root.scrollY
            width: root.contentWidth
            height: root.contentHeight

            Repeater {
                model: root.captionLanes.length
                delegate: Rectangle {
                    required property int index
                    x: root.scrollX
                    y: Theme.trackGap + index * root.captionPitch
                    width: root.laneWidth
                    height: root.captionLaneHeight
                    radius: Theme.radiusSmall
                    color: Theme.field
                    Accessible.ignored: true
                }
            }
            Repeater {
                model: lane.captionRows // kept by position, as the clips are
                delegate: CaptionBlock {
                    id: captionBlock
                    required property int index
                    readonly property var modelData: lane.captionItems[index] || root._noCaption
                    readonly property var cue: modelData.cue
                    readonly property var shown: root._shownCaption(cue)
                    visible: index < lane.captionItems.length
                    x: root.tickX(shown.start)
                    y: Theme.trackGap + modelData.row * root.captionPitch
                    z: selected ? 1 : 0
                    width: Math.max(Theme.space2, root.tickX(shown.end - shown.start))
                    height: root.captionLaneHeight
                    text: cue.text
                    times: qsTr("%1 to %2").arg(Format.timecode(shown.start, root.fpsNum, root.fpsDen)).arg(Format.timecode(shown.end, root.fpsNum, root.fpsDen))
                    selected: root.selectedCaption === root.captionKey(cue)
                    overlaps: modelData.overlaps
                    onOpened: root.openCaption(cue)
                    onDragStarted: part => root._beginCaption(cue, part)
                    onDragged: (part, dx) => root._captionBy(part, dx)
                    onDragEnded: root._endCaption()
                }
            }

            Repeater {
                model: root.tracks.length
                delegate: Rectangle {
                    required property int index
                    readonly property var modelData: root.tracks[index] || root._noTrack
                    y: root.trackOffset + Theme.trackGap + index * root.trackPitch
                    x: root.scrollX
                    width: root.laneWidth
                    height: Theme.trackHeight
                    radius: Theme.radiusSmall
                    color: Theme.field
                    opacity: modelData.hidden || modelData.muted ? 0.6 : 1
                    border.width: root._drag !== null && root._drag.type === "move" && root._drag.to === index
                                  && root._drag.home !== index ? Theme.borderWidth : 0
                    border.color: Theme.accent
                    Accessible.ignored: true
                }
            }
            Repeater {
                // Rows are kept by position: a snapshot that arrives between press and release must not
                // replace the item whose handler holds the drag. Zooming in and out changes how many
                // clips are near the window, and rows out of use wait hidden for the next step.
                model: lane.rows
                delegate: ClipItem {
                    id: clipItem
                    required property int index
                    readonly property var modelData: lane.items[index] || root._noItem
                    visible: index < lane.items.length
                    readonly property var src: modelData.clip
                    readonly property var track: root.tracks[modelData.ti] || root._noTrack
                    readonly property var shown: root._shown(src, modelData.ti)
                    clipId: src.id
                    kind: src.kind || track.kind
                    label: src.label || ""
                    start: shown.start
                    duration: shown.duration
                    pixelsPerSecond: root.pixelsPerSecond
                    fpsNum: root.fpsNum
                    fpsDen: root.fpsDen
                    selected: root.selection.indexOf(src.id) >= 0
                    marked: root.marked.indexOf(src.id) >= 0
                    dragging: shown.moving
                    trimmingStart: shown.trim === "start"
                    trimmingEnd: shown.trim === "end"
                    locked: track.locked === true
                    muted: track.muted === true || track.hidden === true
                    linked: src.link !== undefined
                    outOfSync: src.out_of_sync || 0
                    grouped: src.group !== undefined
                    follow: src.follow === true
                    waveform: src.waveform || ""
                    viewFrom: (lane.page - 1) * lane.width - x
                    viewTo: (lane.page + 2) * lane.width - x
                    labelOffset: Math.max(0, root.scrollX - root.tickX(shown.start))
                    thumb: src.thumb || ""
                    x: root.tickX(shown.start)
                    y: root.trackOffset + Theme.trackGap + shown.track * root.trackPitch
                    z: shown.moving ? 2 : (selected ? 1 : 0)
                    onTapped: mode => root._tapClip(src.id, mode)
                    onDoubleTapped: root.clipOpened(src.id)
                    onMoveBegan: alone => {
                        root._alt = alone
                        root._beginMove(src.id)
                    }
                    onMoveDelta: (dx, dy) => root._moveBy(dx, dy)
                    onMoveEnded: {
                        root._endMove()
                        root._alt = false
                    }
                    onTrimBegan: (edge, alone) => {
                        root._alt = alone
                        root._beginTrim(src.id, edge)
                    }
                    onTrimDelta: (edge, dx) => root._trimBy(edge, dx)
                    onTrimEnded: edge => {
                        root._endTrim(edge)
                        root._alt = false
                    }
                    onMenuRequested: (x, y) => {
                        if (root.selection.indexOf(src.id) < 0)
                            root._tapClip(src.id, "replace")
                        root.clipMenuRequested(src.id, x, y)
                    }
                }
            }
            Rectangle {  // marquee
                visible: root._marquee !== null
                x: root._marquee ? root._marquee.x : 0
                y: root._marquee ? root._marquee.y : 0
                width: root._marquee ? root._marquee.w : 0
                height: root._marquee ? root._marquee.h : 0
                color: Theme.selectedFill
                border.width: Theme.borderWidth
                border.color: Theme.accent
                z: 3
            }
        }

        // the intentional empty state: a dashed drop target, not a bare lane
        Item {
            id: emptyHint
            objectName: Theme.phone ? "Add media here" : qsTr("Drag media here")
            visible: root.empty
            enabled: false
            anchors.centerIn: parent
            width: Math.min(parent.width - Theme.space5, Theme.space6 * 10 + Theme.space4)
            height: Theme.trackHeight + Theme.space4
            Accessible.role: Accessible.Grouping
            Accessible.name: Theme.phone ? qsTr("Add media here") : qsTr("Drag media here")
            DashedOutline { anchors.fill: parent; stroke: Theme.outline }
            Row {
                anchors.centerIn: parent
                spacing: Theme.space2
                Icon { name: "film"; color: Theme.muted; anchors.verticalCenter: parent.verticalCenter }
                Txt {
                    text: Theme.phone ? qsTr("Add media to start") : qsTr("Drag media here")
                    font.weight: Font.Medium
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
        }

        // pointer gestures on the empty lane
        TapHandler {
            onTapped: eventPoint => {
                var p = root._contentPoint(eventPoint.position.x, eventPoint.position.y)
                if (root.clipAt(p.x, p.y) === null) {
                    root.forceActiveFocus()
                    root.select([])
                }
            }
        }
        DragHandler {    // mouse: marquee
            id: marquee
            target: null
            // never steal a drag a clip's own handler already owns
            grabPermissions: PointerHandler.CanTakeOverFromItems | PointerHandler.CanTakeOverFromHandlersOfDifferentType | PointerHandler.ApprovesTakeOverByAnything
            acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
            property var base: []
            property bool ours: false
            onActiveChanged: {
                if (active) {
                    var p = root._contentPoint(centroid.pressPosition.x, centroid.pressPosition.y)
                    ours = root.clipAt(p.x, p.y) === null
                    base = (centroid.modifiers & Qt.ShiftModifier) ? root.selection.slice() : []
                } else {
                    ours = false
                    root._marquee = null
                }
            }
            onCentroidChanged: {
                if (!active || !ours)
                    return
                var a = root._contentPoint(centroid.pressPosition.x, centroid.pressPosition.y)
                var b = root._contentPoint(centroid.position.x, centroid.position.y)
                root._marquee = { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y),
                                  w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) }
                var ids = TimelineMath.inRect(root.tracks, root.pixelsPerSecond, root.trackPitch,
                                              Theme.trackHeight, a.x, a.y - root.trackOffset - Theme.trackGap,
                                              b.x, b.y - root.trackOffset - Theme.trackGap)
                root.select(base.concat(ids.filter(function (i) { return base.indexOf(i) < 0 })))
            }
        }
        DragHandler {    // touch: pan (a selected clip handles its own drag)
            id: pan
            target: null
            grabPermissions: PointerHandler.CanTakeOverFromItems | PointerHandler.CanTakeOverFromHandlersOfDifferentType | PointerHandler.ApprovesTakeOverByAnything
            acceptedDevices: PointerDevice.TouchScreen
            property real x0: 0
            property real y0: 0
            property bool ours: false
            onActiveChanged: {
                if (active) {
                    var p = root._contentPoint(centroid.pressPosition.x, centroid.pressPosition.y)
                    var hit = root.clipAt(p.x, p.y)
                    ours = hit === null || root.selection.indexOf(hit.clip.id) < 0
                    x0 = root.scrollX
                    y0 = root.scrollY
                }
            }
            onCentroidChanged: if (active && ours)
                root.scrollTo(x0 - (centroid.position.x - centroid.pressPosition.x),
                              y0 - (centroid.position.y - centroid.pressPosition.y))
        }
        PinchHandler {
            id: pinch
            target: null
            property real pps0: 1
            property real scroll0: 0
            onActiveChanged: if (active) {
                pps0 = root.pixelsPerSecond
                scroll0 = root.scrollX
            }
            onActiveScaleChanged: if (active) {
                var z = TimelineMath.zoomAround(pps0, activeScale, centroid.position.x, scroll0,
                                                Theme.minPixelsPerSecond, Theme.maxPixelsPerSecond)
                root.pixelsPerSecond = z.pps
                root.scrollX = Math.min(z.scrollX, root.maxScrollX)
            }
        }
    }

    // track headers
    Item {
        x: 0
        y: Theme.rulerHeight
        width: root.headerWidth
        height: root.laneHeight
        clip: true
        Item {
            y: -root.scrollY
            width: parent.width
            height: root.contentHeight
            Repeater {
                model: root.captionLanes.length
                delegate: Item {
                    required property int index
                    readonly property var laneData: root.captionLanes[index]
                    y: Theme.trackGap + index * root.captionPitch
                    width: parent.width
                    height: root.captionLaneHeight
                    Accessible.role: Accessible.ListItem
                    Accessible.name: laneData.language !== "" ? laneData.language
                            : (laneData.lane === 0 ? qsTr("Primary captions") : qsTr("Caption lane %1").arg(laneData.lane + 1))
                    Txt {
                        anchors.fill: parent
                        anchors.leftMargin: Theme.space2
                        text: parent.laneData.language !== "" ? parent.laneData.language
                                : (parent.laneData.lane === 0 ? qsTr("Captions") : qsTr("Captions %1").arg(parent.laneData.lane + 1))
                        small: true
                        elide: Text.ElideRight
                        verticalAlignment: Text.AlignVCenter
                    }
                }
            }
            Repeater {
                model: root.tracks.length
                delegate: TrackHeader {
                    required property int index
                    readonly property var modelData: root.tracks[index] || root._noTrack
                    canMoveUp: index > 0 && root.tracks[index - 1] !== undefined && root.tracks[index - 1].kind === modelData.kind
                    canMoveDown: root.tracks[index + 1] !== undefined && root.tracks[index + 1].kind === modelData.kind
                    onReordered: step => root.trackReordered(modelData.id, step)
                    onRemoveRequested: root.trackRemoveRequested(modelData.id)
                    y: root.trackOffset + Theme.trackGap + index * root.trackPitch
                    width: root.headerWidth
                    height: Theme.trackHeight
                    kind: modelData.kind
                    title: modelData.name || ""
                    locked: modelData.locked === true
                    muted: modelData.muted === true
                    hidden: modelData.hidden === true
                    solo: modelData.solo === true
                    onSwitched: (prop, value) => root.trackSwitched(modelData.id, prop, value)
                }
            }
        }
    }

    // corner: the playhead timecode
    Rectangle {
        width: root.headerWidth
        height: Theme.rulerHeight
        color: Theme.panel
        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: Theme.borderWidth
            color: Theme.border
        }
        Timecode {
            visible: !Theme.phone
            anchors.centerIn: parent
            ticks: root.playhead
            fpsNum: root.fpsNum
            fpsDen: root.fpsDen
        }
    }

    Ruler {
        x: root.headerWidth
        width: root.laneWidth
        pixelsPerSecond: root.pixelsPerSecond
        scrollX: root.scrollX
        fpsNum: root.fpsNum
        fpsDen: root.fpsDen
        markers: root.markers
        onSeekRequested: ticks => {
            root.forceActiveFocus()
            root.seekRequested(ticks)
        }
        onMarkerMenuRequested: (id, x, y) => root.markerMenuRequested(id, x, y)
        onRangePicked: (from, to, x) => {
            var at = mapToItem(null, x, height)
            root.rangeMenuRequested(from, to, at.x, at.y)
        }
        onMarkerActivated: id => {
            root.forceActiveFocus()
            for (var i = 0; i < root.markers.length; i++)
                if (root.markers[i].id === id)
                    root.seekRequested(root.markers[i].at)
        }
    }

    // playhead and snap guide above everything, clipped to the lane
    Item {
        x: root.headerWidth
        width: root.laneWidth
        height: root.height
        clip: true
        enabled: false
        SnapGuide {
            visible: root.guideAt >= 0
            x: root.tickX(root.guideAt) - root.scrollX
            y: Theme.rulerHeight
            height: root.laneHeight
        }
        Playhead {
            id: head
            x: root.tickX(root.playhead) - root.scrollX - width / 2
            height: root.height
            z: 5
        }
    }

    WheelHandler {
        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
        onWheel: event => {
            var cmd = (event.modifiers & (Qt.ControlModifier | Qt.MetaModifier)) !== 0
            var dx = event.angleDelta.x, dy = event.angleDelta.y
            if (event.pixelDelta.x !== 0 || event.pixelDelta.y !== 0) {
                dx = event.pixelDelta.x
                dy = event.pixelDelta.y
            }
            if (cmd) {
                root.zoomBy(Math.exp(dy / 240), point.position.x - root.headerWidth)
            } else if ((event.modifiers & Qt.ShiftModifier) !== 0 || dx !== 0 || root.maxScrollY === 0) {
                root.scrollTo(root.scrollX - (dx !== 0 ? dx : dy), root.scrollY)
            } else {
                root.scrollTo(root.scrollX, root.scrollY - dy)
            }
        }
    }
    ThemedScrollBar {
        x: root.headerWidth
        y: root.height - height
        width: root.laneWidth
        orientation: Qt.Horizontal
        size: root.contentWidth > 0 ? Math.min(1, root.laneWidth / root.contentWidth) : 1
        position: root.contentWidth > 0 ? root.scrollX / root.contentWidth : 0
        onPositionChanged: if (pressed) root.scrollTo(position * root.contentWidth, root.scrollY)
        z: 6
    }


    // What a clip looks like right now: its model values, or the live drag preview.
    function _shown(clip, trackIndex) {
        var d = _drag
        var out = { start: clip.start, duration: clip.duration, track: trackIndex, moving: false, trim: "" }
        if (d === null)
            return out
        if (d.type === "move" && d.ids.indexOf(clip.id) >= 0) {
            out.moving = true
            if (d.ids.length === 1) {
                out.start = d.start
                out.track = d.to
            } else {
                out.start = clip.start + d.delta
            }
        } else if (d.type === "trim" && d.lead === clip.id) {
            out.start = d.start
            out.duration = d.duration
            out.trim = d.edge
        }
        return out
    }
}
