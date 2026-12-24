import QtQuick

// The timeline as the views read it. The editor sends the timeline as a full copy first, then as
// deltas: the header, the captions and the track rows when they changed, the clips that changed, and the ids of
// clips that were removed. `apply` takes each delta in the order it arrives and rebuilds `current`:
// the header fields plus `captions` and `tracks`, each track with its clips in the order `clip_ids` gives. Clip
// objects are kept by id, so a delta that changes one clip replaces only that object.
QtObject {
    id: store
    // The header fields and `tracks`, as the views read them.
    readonly property var current: _current

    property var _header: ({})
    property var _captions: []
    property var _rows: []
    property var _clips: ({})
    property var _current: ({ captions: [], tracks: [] })

    function apply(text) {
        var delta = JSON.parse(text)
        if (delta.full)
            _clips = ({})
        if (delta.header !== null)
            _header = delta.header
        if (delta.captions !== null)
            _captions = delta.captions
        if (delta.tracks !== null)
            _rows = delta.tracks
        for (var c = 0; c < delta.clips.length; c++)
            _clips[delta.clips[c].id] = delta.clips[c]
        for (var r = 0; r < delta.removed.length; r++)
            delete _clips[delta.removed[r]]
        _rebuild()
    }

    function _rebuild() {
        var tracks = []
        for (var t = 0; t < _rows.length; t++) {
            var row = _rows[t]
            var clips = []
            for (var i = 0; i < row.clip_ids.length; i++)
                clips.push(_clips[row.clip_ids[i]])
            tracks.push(Object.assign({}, row, { clips: clips }))
        }
        _current = Object.assign({}, _header, { captions: _captions, tracks: tracks })
    }
}
