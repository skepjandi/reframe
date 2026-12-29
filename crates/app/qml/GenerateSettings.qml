import QtQuick

// What generated media is made with: models on this device to download, and services the user has an
// account with, or a server of their own. A key can be set and deleted, never read. Properties:
// making (the published JSON), models (the published on-device models), run (the assistant's action),
// act (the session's), hasProject. Signal: linkRequested(address).
Modal {
    id: root
    property var making: ({ on: false, studios: [], cents: 0, limit: 200 })
    property var models: ({ can_download: false, models: [] })
    property var run: function (action, args) { return ({ ok: false }) }
    property var act: function (action, args) { return ({ ok: false }) }
    property bool hasProject: false
    readonly property var limits: [100, 200, 500, 1000, 2500]
    readonly property var here: models.models.filter(function (model) { return model.feature === "speak" || model.feature === "paint" })
    readonly property var kindLabels: ({
        picture: qsTr("pictures"), voice_over: qsTr("voices"), music: qsTr("music"), sound_effect: qsTr("sound effects"), video: qsTr("videos")
    })
    signal linkRequested(string address)

    title: qsTr("Models and services")
    acceptText: qsTr("Done")
    rejectText: ""

    component Heading: Txt {
        width: parent.width
        font.weight: Font.DemiBold
        Accessible.role: Accessible.Heading
    }
    component Hint: Txt {
        width: parent.width
        muted: true
        textFormat: Text.PlainText
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space4

        Column {
            width: parent.width
            spacing: Theme.space2
            Heading { text: qsTr("On this device") }
            Hint { text: qsTr("Free, private and without a connection once they are downloaded.") }
        }
        Repeater {
            model: root.here
            ModelEntry {
                required property var modelData
                width: parent.width
                model: modelData
                canDownload: root.models.can_download
                act: root.act
                onLinkRequested: address => root.linkRequested(address)
            }
        }

        Column {
            width: parent.width
            spacing: Theme.space2
            Heading { text: qsTr("Services"); topPadding: Theme.space2 }
            Hint { text: qsTr("With your own account. The words you write go from this device straight to the service, and it charges you there. Video and sound are never sent, and pictures only if you allow it here.") }
        }
        Repeater {
            model: root.making.studios
            Column {
                id: studio
                required property var modelData
                property bool open: false
                readonly property string title: ModelText.service(modelData.id, modelData.name)
                width: parent.width
                spacing: Theme.space2

                function connect() {
                    var given = { studio: modelData.id, key: key.text }
                    if (modelData.takes_address) {
                        given.address = address.text
                        given.picture = picture.text
                        given.speech = speech.text
                    }
                    if (root.run("connect_studio", given).ok) {
                        key.text = ""
                        open = false
                    }
                }

                Heading { text: studio.title }
                Hint {
                    text: qsTr("Makes %1.").arg(studio.modelData.kinds.map(function (kind) { return root.kindLabels[kind] }).join(", ")) + " " + ModelText.keeps(studio.modelData.id)
                }
                Hint { visible: studio.modelData.connected && studio.modelData.takes_address; text: studio.modelData.address; wrapMode: Text.WrapAnywhere }
                Field {
                    id: address
                    visible: studio.open && studio.modelData.takes_address
                    width: parent.width
                    name: qsTr("Address of the server")
                    placeholder: "http://localhost:8080/v1"
                    follows: studio.modelData.address || ""
                }
                Field {
                    id: picture
                    visible: address.visible
                    width: parent.width
                    name: qsTr("Model for pictures")
                    placeholder: qsTr("Model for pictures, if the server has several")
                    follows: studio.modelData.picture || ""
                }
                Field {
                    id: speech
                    visible: address.visible
                    width: parent.width
                    name: qsTr("Model for speech")
                    placeholder: qsTr("Model for speech, if the server has several")
                    follows: studio.modelData.speech || ""
                }
                Field {
                    id: key
                    visible: studio.open
                    width: parent.width
                    password: true
                    name: qsTr("Key for %1").arg(studio.title)
                    placeholder: studio.modelData.same_key ? qsTr("Leave empty to use the key of the chat")
                                 : studio.modelData.needs_key ? qsTr("Key for %1").arg(studio.title) : qsTr("Key, if the server needs one")
                    onAccepted: studio.connect()
                }
                Flow {
                    width: parent.width
                    spacing: Theme.gap
                    Btn {
                        visible: studio.open || !studio.modelData.connected
                        text: studio.open ? qsTr("Save") : qsTr("Connect")
                        name: (studio.open ? qsTr("Save %1") : qsTr("Connect %1")).arg(studio.title)
                        variant: studio.open ? "primary" : "secondary"
                        onActivated: {
                            if (studio.open)
                                studio.connect()
                            else
                                studio.open = true
                        }
                    }
                    Btn {
                        visible: studio.open
                        text: qsTr("Cancel")
                        name: qsTr("Do not connect %1").arg(studio.title)
                        variant: "ghost"
                        onActivated: studio.open = false
                    }
                    Btn {
                        visible: studio.modelData.connected && !studio.open
                        text: qsTr("Disconnect")
                        name: qsTr("Disconnect %1").arg(studio.title)
                        onActivated: root.run("disconnect_studio", { studio: studio.modelData.id })
                    }
                    Btn {
                        visible: !!studio.modelData.terms
                        text: qsTr("Terms")
                        name: qsTr("Terms of %1").arg(studio.title)
                        icon: "external-link"
                        variant: "ghost"
                        onActivated: root.linkRequested(studio.modelData.terms)
                    }
                }
            }
        }

        Toggle {
            text: qsTr("Pictures may be sent to services")
            follows: root.making.pictures === true
            onToggled: on => root.run("send_pictures", { on: on })
        }
        Hint { text: qsTr("Needed to change, fill, extend or enlarge a picture with a service, or to show it what something looks like. You see the pictures and are asked each time, whether you or the agent wants to send them.") }

        Heading { text: qsTr("The agent"); topPadding: Theme.space2 }
        Hint { text: qsTr("It can use the models on this device by itself. For a service it asks each time and shows the words, the pictures and the price.") }
        Toggle {
            text: qsTr("Let the agent ask for generated media")
            follows: root.making.on
            onToggled: on => root.run("switch_making", { on: on })
        }

        Heading { visible: root.hasProject; text: qsTr("Cost in this project"); topPadding: Theme.space2 }
        Dropdown {
            visible: root.hasProject
            width: parent.width
            name: qsTr("Cost limit for generated media in this project")
            model: root.limits.map(function (cents) { return { value: cents, label: qsTr("Up to $%1 in this project").arg((cents / 100).toFixed(2)) } })
            selection: root.limits.indexOf(root.making.limit)
            onPicked: (index, value) => root.run("set_making_limit", { cents: value })
        }
        Hint { visible: root.hasProject; text: qsTr("Used here so far: about $%1. These are estimates; your account shows what was charged.").arg((root.making.cents / 100).toFixed(2)) }
    }
}
