import QtQuick

// Asks whether to download the models that something needs, and says from where. Property: offer
// (names, bytes and hosts, as the action that needs them reported it).
Modal {
    id: root
    property var offer: ({ names: [], bytes: 0, hosts: [] })

    title: qsTr("Download what this needs?")
    acceptText: qsTr("Download")
    rejectText: qsTr("Not now")

    Txt {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        text: ModelText.offer(root.offer)
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }
}
