import QtQuick

// A slot for content the integration wave provides: shows `slot` (a Component) when set, else a
// calm empty state, inset from the panel edge so no text or control touches the border. Content that
// keeps a lane for its scroll bar (`ownLane`) gets the right inset for it, or it would have both.
// Properties: slot, emptyIcon, emptyTitle, emptyHint.
Loader {
    id: host
    property Component slot: null
    property string emptyIcon: "folder-open"
    property string emptyTitle: ""
    property string emptyHint: ""
    anchors.fill: parent
    anchors.leftMargin: Theme.pad
    anchors.rightMargin: item && item.ownLane === true ? 0 : Theme.pad
    anchors.bottomMargin: Theme.pad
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
