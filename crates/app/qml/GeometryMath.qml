pragma Singleton
import QtQuick

// Plain geometry for the player overlays (transform and mask handles). Pixels and degrees only.
QtObject {
    function angleDeg(cx, cy, x, y) {
        return Math.atan2(y - cy, x - cx) * 180 / Math.PI
    }
    // The shortest signed turn from `from` to `to`, in (-180, 180].
    function turn(from, to) {
        var d = (to - from) % 360
        if (d > 180)
            d -= 360
        else if (d <= -180)
            d += 360
        return d
    }
    function dist(ax, ay, bx, by) {
        return Math.hypot(bx - ax, by - ay)
    }
    // The ratio next/prev, 1 when prev is (near) zero so a handle on the center cannot explode.
    function ratio(prev, next) {
        return Math.abs(prev) < 1e-6 ? 1 : next / prev
    }
    function clamp(v, lo, hi) {
        return Math.min(hi, Math.max(lo, v))
    }
}
