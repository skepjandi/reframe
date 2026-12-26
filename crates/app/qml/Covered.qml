pragma Singleton
import QtQuick
import QtQuick.Controls

// The modal popups that are open. What lies behind one cannot be used, so a screen reader must not find
// it either: the base controls set `Accessible.ignored: Covered.hides(root)`.
QtObject {
    property var popups: []
    function change(popup, open) {
        var rest = popups.filter(function (other) { return other && other !== popup })
        popups = open ? rest.concat([popup]) : rest
    }
    function hides(item) {
        return popups.some(function (popup) { return popup && popup.opened }) && !inPopup(item)
    }
    function inPopup(item) {
        for (var at = item; at; at = at.parent)
            if (at === item.Overlay.overlay)
                return true
        return false
    }
}
