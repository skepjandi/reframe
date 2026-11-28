import QtQuick

// The snap guide: a 1 px accent line the full height of its parent, shown instantly (no easing)
// while a drag is snapped. Position it with x. Decorative.
Rectangle {
    width: 1
    color: Theme.accent
    visible: false
    Accessible.ignored: true
}
