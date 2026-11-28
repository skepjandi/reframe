import QtQuick

// A waveform drawn from peak data: `peaks` is an array of 0..1 magnitudes spread evenly over the
// width (one bar per `barWidth` pixels, the peak taken as the max of the samples it covers).
// Properties: peaks, color, barWidth. Decorative: the owning clip names itself.
Canvas {
    id: root
    property var peaks: []
    property color color: Theme.text
    property real barWidth: 2

    Accessible.ignored: true
    renderTarget: Canvas.Image
    onPeaksChanged: requestPaint()
    onColorChanged: requestPaint()
    onWidthChanged: requestPaint()
    onHeightChanged: requestPaint()

    // The bar heights (0..1) for `bars` bars; exposed so the drawing is testable without pixels.
    function bars(count) {
        var out = []
        var n = peaks.length
        if (n === 0 || count <= 0)
            return out
        for (var b = 0; b < count; b++) {
            var from = Math.floor(b * n / count)
            var to = Math.max(from + 1, Math.floor((b + 1) * n / count))
            var peak = 0
            for (var i = from; i < to && i < n; i++) {
                var v = Number(peaks[i])
                if (isFinite(v))
                    peak = Math.max(peak, Math.min(1, Math.abs(v)))
            }
            out.push(peak)
        }
        return out
    }
    onPaint: {
        var ctx = getContext("2d")
        ctx.reset()
        var count = Math.floor(width / barWidth)
        var heights = bars(count)
        ctx.fillStyle = Format.css(color)
        var mid = height / 2
        for (var i = 0; i < heights.length; i++) {
            var h = Math.max(1, heights[i] * height)
            ctx.fillRect(i * barWidth, mid - h / 2, Math.max(1, barWidth - 1), h)
        }
    }
}
