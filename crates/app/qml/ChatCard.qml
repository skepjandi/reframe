import QtQuick

// Something of the agent that waits for the user. Properties: item (the published question).
// comparable (it is about versions that are still there). Signals: decided(decision, without) with once,
// conversation or no, and which of its parts were left out; replied(text); compareRequested().
Rectangle {
    id: root
    property var item: ({})
    readonly property var asked: item.question || ({})
    readonly property bool choice: asked.asks === "choice"
    readonly property bool models: asked.asks === "models"
    readonly property bool open: item.answer === null
    readonly property string title: choice ? asked.question : ChatText.question(asked)
    readonly property var answers: models ? ({ once: qsTr("Downloading"), no: qsTr("Not now"), over: qsTr("No longer needed") }) : ({ once: qsTr("Allowed"), conversation: qsTr("Allowed for this conversation"), no: qsTr("Not allowed"), over: qsTr("No longer needed") })
    property bool comparable: false
    readonly property var parts: asked.parts || []
    property var without: []
    function leaveOut(index, out) {
        var next = without.filter(function (at) { return at !== index })
        if (out)
            next.push(index)
        without = next
    }
    signal decided(string decision, var without)
    signal compareRequested
    signal replied(string text)

    color: open ? Theme.raised : Theme.transparent
    radius: Theme.radius
    border.width: open ? Theme.borderWidth : 0
    border.color: Theme.outline
    implicitHeight: open ? body.implicitHeight + 2 * Theme.pad : over.implicitHeight + Theme.space2 + (again.visible ? again.height : 0)
    Accessible.role: Accessible.Grouping
    Accessible.name: title

    Txt {
        id: over
        visible: !root.open
        width: parent.width
        text: root.title + " " + (root.answers[root.item.answer] || root.item.answer || "")
        textFormat: Text.PlainText
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }
    Btn {
        id: again
        visible: !root.open && root.comparable
        anchors.top: over.bottom
        variant: "ghost"
        icon: "eye"
        text: qsTr("Compare again or choose another")
        onActivated: root.compareRequested()
    }
    Column {
        id: body
        visible: root.open
        x: Theme.pad
        y: Theme.pad
        width: parent.width - 2 * Theme.pad
        spacing: Theme.gap
        Txt {
            visible: root.item.agent !== "reframe"
            width: parent.width
            text: qsTr("Asked by %1").arg(root.item.agent)
            textFormat: Text.PlainText
            muted: true
            small: true
        }
        Txt {
            width: parent.width
            text: root.title
            textFormat: Text.PlainText
            font.weight: Font.DemiBold
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            visible: root.models
            width: parent.width
            text: root.models ? ModelText.offer(root.asked) : ""
            textFormat: Text.PlainText
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            visible: !!root.asked.server
            width: parent.width
            text: qsTr("Tool: %1").arg(root.asked.tool || "")
            textFormat: Text.PlainText
            muted: true
            wrapMode: Text.WrapAnywhere
            elide: Text.ElideNone
        }
        Repeater {
            model: root.choice || root.models ? [] : root.asked.arguments
            Txt {
                required property var modelData
                width: body.width
                text: ChatText.tool(modelData[0]) + ": " + modelData[1]
                textFormat: Text.PlainText
                muted: true
                wrapMode: Text.Wrap
                elide: Text.ElideNone
                // what leaves for a server is shown whole
                maximumLineCount: root.asked.server ? 1000 : 6
            }
        }
        Repeater {
            model: root.choice || root.models ? [] : root.parts
            Column {
                id: part
                required property var modelData
                required property int index
                readonly property bool wanted: root.without.indexOf(index) < 0
                width: body.width
                spacing: Theme.space1
                Check {
                    visible: root.parts.length > 1
                    text: qsTr("%1 of %2").arg(part.index + 1).arg(root.parts.length)
                    follows: part.wanted
                    onToggled: on => root.leaveOut(part.index, !on)
                }
                Repeater {
                    model: part.modelData.arguments
                    Txt {
                        required property var modelData
                        width: body.width
                        text: ChatText.tool(modelData[0]) + ": " + modelData[1]
                        textFormat: Text.PlainText
                        muted: true
                        opacity: part.wanted ? 1 : Theme.disabledOpacity
                        wrapMode: Text.Wrap
                        elide: Text.ElideNone
                    }
                }
                SentPictures {
                    width: body.width
                    files: part.modelData.pictures
                    receiver: root.asked.server || ""
                    opacity: part.wanted ? 1 : Theme.disabledOpacity
                }
            }
        }
        Btn {
            visible: root.comparable
            width: parent.width
            variant: "primary"
            icon: "eye"
            text: qsTr("Compare them")
            onActivated: root.compareRequested()
        }
        Flow {
            width: parent.width
            spacing: Theme.gap
            Btn { visible: !root.choice; text: root.models ? qsTr("Download") : qsTr("Allow"); variant: "primary"; enabled: root.parts.length === 0 || root.without.length < root.parts.length; onActivated: root.decided("once", root.without) }
            Btn { visible: !root.choice && root.asked.may_repeat === true; text: qsTr("Allow for this conversation"); onActivated: root.decided("conversation", []) }
            Btn { visible: !root.choice; text: root.models ? qsTr("Not now") : qsTr("Do not allow"); onActivated: root.decided("no", []) }
            Repeater {
                model: root.choice ? root.asked.options : []
                Btn {
                    required property string modelData
                    text: modelData
                    onActivated: root.replied(modelData)
                }
            }
        }
        Field {
            visible: root.choice
            width: parent.width
            name: qsTr("Your answer")
            placeholder: qsTr("Or answer in your own words")
            onAccepted: if (text.trim() !== "") root.replied(text.trim())
        }
    }
}
