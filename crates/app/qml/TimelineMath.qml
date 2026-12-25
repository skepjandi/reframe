pragma Singleton
import QtQuick

// The timeline's geometry and edit arithmetic, as pure functions of numbers. Time is integer ticks
// (Format.ticksPerSecond per second); pixels come only from `pixelsPerSecond`. TimelineView draws
// from these and emits their results, so the same code is asserted by the UI self-test.
//
// Data shapes (plain JSON, what the host's model produces):
//   track  {id, kind: "main"|"overlay"|"audio", name, locked, muted, hidden, solo, magnetic, clips: [clip]}
//          a magnetic track keeps its clips packed: trims push the later clips, moves reorder them
//   clip   {id, start, duration, label, kind?, sourceOffset?, sourceDuration?, waveform?, thumb?}
//   marker {id, at, label?}
QtObject {
    readonly property real tps: Format.ticksPerSecond

    function finite(v, fallback) {
        return (typeof v === "number" && isFinite(v)) ? v : fallback
    }
    function toX(ticks, pps) {
        return finite(ticks, 0) / tps * pps
    }
    function toTicks(x, pps) {
        return pps > 0 ? Math.round(finite(x, 0) / pps * tps) : 0
    }
    function frame(fpsNum, fpsDen) {
        return Math.max(1, Format.ticksPerFrame(fpsNum, fpsDen))
    }
    function quantize(ticks, frameTicks) {
        return Math.round(finite(ticks, 0) / frameTicks) * frameTicks
    }
    // Sound has its own lanes; everything that is seen can go on any picture track.
    function family(kind) {
        return kind === "audio" ? "audio" : "visual"
    }
    function compatible(clipKind, trackKind) {
        return family(clipKind) === family(trackKind)
    }
    function clipEnd(clip) {
        return clip.start + clip.duration
    }
    function sortedClips(track) {
        return track.clips.slice().sort(function (a, b) { return a.start - b.start })
    }

    // The latest end among all clips (the content length floor).
    function contentEnd(tracks) {
        var end = 0
        for (var t = 0; t < tracks.length; t++)
            for (var c = 0; c < tracks[t].clips.length; c++)
                end = Math.max(end, clipEnd(tracks[t].clips[c]))
        return end
    }
    function find(tracks, clipId) {
        for (var t = 0; t < tracks.length; t++)
            for (var c = 0; c < tracks[t].clips.length; c++)
                if (tracks[t].clips[c].id === clipId)
                    return { track: t, index: c, clip: tracks[t].clips[c] }
        return null
    }
    function trackIndex(tracks, trackId) {
        for (var t = 0; t < tracks.length; t++)
            if (tracks[t].id === trackId)
                return t
        return -1
    }

    // ---- snapping --------------------------------------------------------------------------
    // Every position a drag can snap to: 0, the playhead, markers and the edges of clips not in
    // `excluded` (an array of clip ids). Sorted, without duplicates.
    function snapPoints(tracks, excluded, playhead, markers) {
        var seen = {}
        var out = []
        function add(v) {
            if (!seen[v]) {
                seen[v] = true
                out.push(v)
            }
        }
        add(0)
        if (playhead !== undefined && playhead !== null)
            add(playhead)
        for (var m = 0; m < (markers || []).length; m++)
            add(markers[m].at)
        for (var t = 0; t < tracks.length; t++) {
            for (var c = 0; c < tracks[t].clips.length; c++) {
                var clip = tracks[t].clips[c]
                if (excluded.indexOf(clip.id) >= 0)
                    continue
                add(clip.start)
                add(clipEnd(clip))
            }
        }
        out.sort(function (a, b) { return a - b })
        return out
    }
    // The point within `threshold` of `value` that is nearest, or null.
    function nearest(value, points, threshold) {
        var best = null
        var bestDist = threshold
        for (var i = 0; i < points.length; i++) {
            var d = Math.abs(points[i] - value)
            if (d <= bestDist) {
                best = points[i]
                bestDist = d
            }
        }
        return best
    }
    // Snaps a clip that would span [start, start+duration): its start or its end may land on a
    // point. Returns {start, point}; point is null when nothing snapped.
    function snapSpan(start, duration, points, threshold) {
        var a = nearest(start, points, threshold)
        var b = nearest(start + duration, points, threshold)
        if (a === null && b === null)
            return { start: start, point: null }
        var da = a === null ? Infinity : Math.abs(a - start)
        var db = b === null ? Infinity : Math.abs(b - (start + duration))
        return da <= db ? { start: a, point: a } : { start: b - duration, point: b }
    }

    // ---- placing clips -----------------------------------------------------------------------
    // The start closest to `start` where [s, s+duration) overlaps no clip of `clips` except
    // `excludeIds`, and s >= 0. The gap search is exact, so the result is deterministic.
    function fit(clips, excludeIds, start, duration) {
        var others = clips.filter(function (c) { return excludeIds.indexOf(c.id) < 0 })
            .sort(function (a, b) { return a.start - b.start })
        var best = null
        var bestDist = Infinity
        var gapStart = 0
        function consider(lo, hi) {            // a gap [lo, hi), hi may be Infinity
            if (hi - lo < duration)
                return
            var s = Math.min(Math.max(start, lo), hi - duration)
            var d = Math.abs(s - start)
            if (d < bestDist) {
                best = s
                bestDist = d
            }
        }
        for (var i = 0; i < others.length; i++) {
            consider(gapStart, others[i].start)
            gapStart = Math.max(gapStart, clipEnd(others[i]))
        }
        consider(gapStart, Infinity)
        return best
    }
    // Where a clip that would span [start, start + duration) goes on a packed track: the cut it has
    // to be dropped at, in the track as it is. A clip changes places with a neighbour once it covers
    // the neighbour's middle; `from` is where the drag started, or null for a clip from elsewhere.
    function insertion(clips, excludeIds, start, duration, from) {
        var others = clips.filter(function (c) { return excludeIds.indexOf(c.id) < 0 })
            .sort(function (a, b) { return a.start - b.start })
        var edge = from === null ? start + duration / 2 : (start > from ? start + duration : start)
        var cut = 0
        for (var i = 0; i < others.length; i++) {
            if (others[i].start + others[i].duration / 2 >= edge)
                break
            cut = clipEnd(others[i])
        }
        return cut
    }
    // Where trimming the clip's start edge to `proposed` ends up: clamped by the neighbour on the
    // left, by what is left of the clip (>= one frame), and by the media that exists before it.
    function trimStart(clip, track, proposed, frameTicks) {
        var end = clipEnd(clip)
        var lo = track.magnetic ? -Infinity : 0
        for (var i = 0; i < track.clips.length && !track.magnetic; i++) {
            var o = track.clips[i]
            if (o.id !== clip.id && clipEnd(o) <= clip.start)
                lo = Math.max(lo, clipEnd(o))
        }
        if (clip.sourceOffset !== undefined)
            lo = Math.max(lo, clip.start - clip.sourceOffset)
        return Math.min(Math.max(proposed, lo), end - frameTicks)
    }
    // Same for the end edge; returns the new end.
    function trimEnd(clip, track, proposed, frameTicks) {
        var hi = Infinity
        for (var i = 0; i < track.clips.length && !track.magnetic; i++) {
            var o = track.clips[i]
            if (o.id !== clip.id && o.start >= clipEnd(clip))
                hi = Math.min(hi, o.start)
        }
        if (clip.sourceDuration !== undefined)
            hi = Math.min(hi, clip.start + clip.sourceDuration - (clip.sourceOffset || 0))
        return Math.max(Math.min(proposed, hi), clip.start + frameTicks)
    }
    // Whether a split at `at` leaves two pieces of at least one frame.
    function canSplit(clip, at, frameTicks) {
        return at - clip.start >= frameTicks && clipEnd(clip) - at >= frameTicks
    }

    // ---- model edits (pure: return new tracks, never mutate) ------------------------------------
    function _copy(tracks) {
        return tracks.map(function (t) {
            return Object.assign({}, t, { clips: t.clips.map(function (c) { return Object.assign({}, c) }) })
        })
    }
    function applyMove(tracks, clipId, toTrackId, start) {
        var out = _copy(tracks)
        var hit = find(out, clipId)
        var to = trackIndex(out, toTrackId)
        if (!hit || to < 0)
            return out
        var clip = out[hit.track].clips.splice(hit.index, 1)[0]
        clip.start = start
        out[to].clips.push(clip)
        return out
    }
    function applyTrim(tracks, clipId, edge, start, duration) {
        var out = _copy(tracks)
        var hit = find(out, clipId)
        if (!hit)
            return out
        var clip = hit.clip
        if (edge === "start" && clip.sourceOffset !== undefined)
            clip.sourceOffset += start - clip.start
        clip.start = start
        clip.duration = duration
        return out
    }
    // Splits into [start, at) keeping the id and [at, end) with `newId`.
    function applySplit(tracks, clipId, at, newId) {
        var out = _copy(tracks)
        var hit = find(out, clipId)
        if (!hit)
            return out
        var left = hit.clip
        var right = Object.assign({}, left, { id: newId, start: at, duration: clipEnd(left) - at })
        if (left.sourceOffset !== undefined)
            right.sourceOffset = left.sourceOffset + (at - left.start)
        left.duration = at - left.start
        out[hit.track].clips.splice(hit.index + 1, 0, right)
        return out
    }
    function applyDelete(tracks, ids) {
        return _copy(tracks).map(function (t) {
            t.clips = t.clips.filter(function (c) { return ids.indexOf(c.id) < 0 })
            return t
        })
    }

    // ---- ruler ---------------------------------------------------------------------------------
    readonly property var rulerSteps: [0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600]
    // Major tick spacing in seconds: the smallest nice step that is at least `minPx` wide.
    function majorStep(pps, minPx) {
        for (var i = 0; i < rulerSteps.length; i++)
            if (rulerSteps[i] * pps >= minPx)
                return rulerSteps[i]
        return rulerSteps[rulerSteps.length - 1]
    }
    // Ruler marks covering [fromTicks, toTicks]: [{at (ticks), major (bool)}]; five minor ticks per
    // major.
    function rulerMarks(pps, fromTicks, toTicks, minPx) {
        var major = majorStep(pps, minPx)
        var minor = major / 5
        var out = []
        var first = Math.max(0, Math.floor(fromTicks / tps / minor))
        var last = Math.ceil(toTicks / tps / minor)
        for (var i = first; i <= last && out.length < 4000; i++)
            out.push({ at: Math.round(i * minor * tps), major: i % 5 === 0 })
        return out
    }
    function rulerLabel(ticks, major) {
        var secs = ticks / tps
        if (major >= 1)
            return Format.duration(ticks)
        return (Math.round(secs * 100) / 100).toFixed(major < 0.1 ? 2 : 1) + "s"
    }

    // ---- zoom and range --------------------------------------------------------------------------
    // The zoom and scroll that keep the time under `anchorX` (viewport px) fixed.
    function zoomAround(pps, factor, anchorX, scrollX, minPps, maxPps) {
        var next = Math.min(Math.max(pps * factor, minPps), maxPps)
        var timeAtAnchor = (scrollX + anchorX) / pps
        return { pps: next, scrollX: Math.max(0, timeAtAnchor * next - anchorX) }
    }
    // The pixels per second that fit [0, ticks] into `viewportPx`.
    function fitPps(ticks, viewportPx, minPps, maxPps) {
        if (!(ticks > 0))
            return minPps
        return Math.min(Math.max(viewportPx / (ticks / tps), minPps), maxPps)
    }
    // Clips of `track` that intersect the pixel window [loPx, hiPx).
    function visible(track, pps, loPx, hiPx) {
        var out = []
        for (var i = 0; i < track.clips.length; i++) {
            var c = track.clips[i]
            if (toX(clipEnd(c), pps) >= loPx && toX(c.start, pps) <= hiPx)
                out.push(c)
        }
        return out
    }
    // Ids of the clips whose rectangles intersect the content-space rectangle (marquee).
    function inRect(tracks, pps, trackPitch, trackH, x0, y0, x1, y1) {
        var left = Math.min(x0, x1), right = Math.max(x0, x1)
        var top = Math.min(y0, y1), bottom = Math.max(y0, y1)
        var ids = []
        for (var t = 0; t < tracks.length; t++) {
            var ty = t * trackPitch
            if (ty + trackH < top || ty > bottom)
                continue
            for (var c = 0; c < tracks[t].clips.length; c++) {
                var clip = tracks[t].clips[c]
                if (toX(clipEnd(clip), pps) >= left && toX(clip.start, pps) <= right)
                    ids.push(clip.id)
            }
        }
        return ids
    }
    // Test fixture: `count` clips of 2 s spread over `trackCount` tracks (`seed`-free, exact).
    function fixture(count, trackCount) {
        var tracks = []
        for (var t = 0; t < trackCount; t++) {
            var kind = t === trackCount - 1 ? "audio" : (t === 0 ? "video" : "overlay")
            tracks.push({ id: "t" + t, kind: kind, name: "Track " + (t + 1), locked: false, // not text // not text
                          muted: false, hidden: false, solo: false, clips: [] })
        }
        for (var i = 0; i < count; i++) {
            var tr = tracks[i % trackCount]
            var n = Math.floor(i / trackCount)
            tr.clips.push({ id: "c" + i, start: Math.round(n * 2.5 * tps), duration: Math.round(2 * tps),
                            label: "Clip " + i }) // not text // not text
        }
        return tracks
    }
}
