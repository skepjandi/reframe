import QtQuick

// Stacks toasts bottom-center of its parent. show(text, kind, actionText) adds one that removes
// itself after Theme.toastDuration (errors stay twice as long). Signal: actionTriggered(int id).
Item {
    id: root
    property int count: toasts.count
    // space kept free at the bottom (the phone's toolbar)
    property real bottomInset: 0
    property int _next: 1
    signal actionTriggered(int id)

    function show(text, kind, actionText) {
        var id = _next++
        toasts.append({ id: id, text: text, kind: kind || "info", actionText: actionText || "" })
        return id
    }
    function dismiss(id) {
        for (var i = 0; i < toasts.count; i++)
            if (toasts.get(i).id === id) {
                toasts.remove(i)
                return
            }
    }
    function clear() {
        toasts.clear()
    }

    anchors.fill: parent
    z: 1000
    ListModel { id: toasts }
    Column {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.space5 + root.bottomInset
        spacing: Theme.gap
        Repeater {
            model: toasts
            delegate: Toast {
                id: toast
                maxWidth: root.width - 2 * Theme.space4
                // read through `model`: redeclaring `text` as a required property would shadow the
                // Toast's own and leave its content empty
                readonly property int toastId: model.id
                text: model.text
                kind: model.kind
                actionText: model.actionText
                onAction: root.actionTriggered(toastId)
                onDismissed: root.dismiss(toastId)
                opacity: 0
                Component.onCompleted: opacity = 1
                Behavior on opacity { NumberAnimation { duration: Theme.durationFast } }
                Timer {
                    interval: toast.kind === "error" ? 2 * Theme.toastDuration : Theme.toastDuration
                    running: true
                    onTriggered: root.dismiss(toast.toastId)
                }
            }
        }
    }
}
