import QtQuick
import QtQuick.Layouts

// What a wish costs, whether something leaves the device, and the button that begins it. In the panel
// *Generate* and beside a layer it says the same.
// Properties: asked (what the assistant's `price_making` takes, or null), way ({ maker, can }), prompts (there
//   are words, or none are needed), text (of the button), run (the assistant's action), making (the published JSON).
// Signal: makeRequested(asked) with the price that was shown.
ColumnLayout {
    id: root
    property var asked: null
    property var way: null
    property bool prompts: true
    property string text: qsTr("Make it")
    property var making: ({})
    property var run: function (action, args) { return ({ ok: false }) }
    signal makeRequested(var asked)
    readonly property string service: way !== null ? ModelText.service(way.maker.id, way.maker.name) : ""
    readonly property string price: answer.cents > 0 ? (answer.cents / 100).toFixed(2) : ""
    // what the assistant says to that: {cents, sent, pictures}, or {problem}
    property var answer: ({ problem: "" })
    readonly property bool canMake: answer.problem === undefined
    readonly property string wait: !answer.takes ? "" : answer.takes < 90 ? qsTr("It takes about 1 minute.")
            : qsTr("It takes about %n minutes.", "", Math.round(answer.takes / 60))
    spacing: Theme.space2

    onAskedChanged: later.restart()
    onMakingChanged: later.restart()
    Timer { id: later; interval: 200; onTriggered: root.look() }
    function look() {
        answer = asked !== null && prompts ? run("price_making", asked).result || { problem: "" } : { problem: "" }
    }
    function make() {
        // the price that is shown is the one that was worked out for these very words
        look()
        if (canMake)
            makeRequested(Object.assign({ cents: answer.cents }, asked))
    }

    component Hint: Txt {
        Layout.fillWidth: true
        small: true
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }
    Hint {
        visible: root.canMake && root.answer.pictures > 0
        text: qsTr("You see the pictures and are asked before they are sent.")
    }
    Hint {
        visible: root.way !== null && root.answer.problem !== ""
        text: !root.canMake ? Format.told(root.answer.problem)
              : root.way !== null && root.way.maker.here ? [qsTr("Made on this device. Nothing is sent and it costs nothing."), root.wait].join(" ").trim()
              : root.answer.cents === 0 ? qsTr("The words go to %1.").arg(root.service)
              : qsTr("The words go to %1, which charges your account about $%2.").arg(root.service).arg(root.price)
        color: root.canMake ? Theme.muted : Theme.danger
    }
    Btn {
        Layout.fillWidth: true
        variant: "primary"
        icon: "sparkles"
        enabled: root.canMake
        text: root.canMake && root.price !== "" ? qsTr("%1 for about $%2").arg(root.text).arg(root.price) : root.text
        onActivated: root.make()
    }
}
