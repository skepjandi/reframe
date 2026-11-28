import QtQuick

// A slot for content the integration wave provides: shows `slot` (a Component) when set, else a
// calm empty state. Properties: slot, emptyIcon, emptyTitle, emptyHint.
Loader {
    id: host
    property Component slot: null
    property string emptyIcon: "folder-open"
    property string emptyTitle: ""
    property string emptyHint: ""
    anchors.fill: parent
    sourceComponent: slot ? slot : placeholder
    Component {
        id: placeholder
        EmptyState {
            icon: host.emptyIcon
            title: host.emptyTitle
            hint: host.emptyHint
        }
    }
}
