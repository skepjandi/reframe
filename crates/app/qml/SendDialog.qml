import QtQuick

// Asks before pictures go to a service, every time: the pictures as they are sent, the words and the price.
// Properties: job (one of the published `making.jobs` whose state is `asking`), service (its name).
// Signal: answered(yes).
Modal {
    id: root
    property var job: null
    property string service: ""
    readonly property var pictures: job !== null && job.pictures ? job.pictures : []
    readonly property var sent: job !== null && job.sent ? job.sent : ({})
    property bool _said: false
    signal answered(bool yes)

    title: pictures.length === 1 ? qsTr("Send this picture to %1?").arg(service) : qsTr("Send these pictures to %1?").arg(service)
    acceptText: job !== null && job.cents > 0 ? qsTr("Send for about $%1").arg((job.cents / 100).toFixed(2)) : qsTr("Send")
    rejectText: qsTr("Do not send")
    onOpened: _said = false
    onAccepted: {
        _said = true
        answered(true)
    }
    onClosed: {
        if (!_said)
            answered(false)
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3
        SentPictures {
            width: parent.width
            files: root.pictures
            receiver: root.service
        }
        Txt {
            width: parent.width
            text: root.sent.prompt || ""
            textFormat: Text.PlainText
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            width: parent.width
            text: qsTr("Only this is sent, without the place, the date or the camera. You are asked every time.")
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
}
