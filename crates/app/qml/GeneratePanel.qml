import QtQuick
import QtQuick.Layouts

// Makes a picture, a voice-over, music, a sound effect or a video, on this device or with the user's
// own account at a service. What is sent and what it costs stands above the button; the result joins
// the project's media. Properties: making (the published JSON), run (the assistant's action).
// assets (the published media), design (the clip of the open graphic, or "").
// Signals: setupRequested(), makeRequested(asked), assetAdded(id), assetPlaced(id), linkRequested(address).
ScrollArea {
    id: root
    name: qsTr("Generate")
    property var making: ({ makers: [], jobs: [], notes: [], cents: 0, limit: 0 })
    property var run: function (action, args) { return ({ ok: false }) }
    signal setupRequested
    signal makeRequested(var asked)
    signal assetAdded(string id)
    signal assetPlaced(string id)
    property var assets: []
    property string design: ""
    readonly property var pictures: assets.filter(function (asset) { return asset.kind === "image" && !asset.missing })

    readonly property var labels: ({
        picture: qsTr("Picture"), voice_over: qsTr("Voice-over"), music: qsTr("Music"),
        sound_effect: qsTr("Sound effect"), video: qsTr("Video")
    })
    readonly property var hints: ({
        picture: qsTr("Describe the picture: what is in it, the light, the style"),
        voice_over: qsTr("The words to speak"),
        music: qsTr("Describe the music: mood, instruments, speed, with or without singing"),
        sound_effect: qsTr("Describe the sound, such as rain on a tin roof"),
        video: qsTr("Describe what happens, and how the camera moves")
    })
    readonly property var shapeLabels: ({ "16:9": qsTr("Wide"), "9:16": qsTr("Tall"), "1:1": qsTr("Square") })

    // what can be made with what is set up
    readonly property var kinds: Object.keys(labels).filter(function (kind) {
        return root.making.makers.some(function (maker) { return maker.can.some(function (can) { return can.kind === kind }) })
    })
    property string wantedKind: "picture"
    readonly property string kind: kinds.indexOf(wantedKind) >= 0 ? wantedKind : (kinds[0] || "")
    // who can make it: [{key, maker, can, label}]
    readonly property var ways: {
        var found = []
        making.makers.forEach(function (maker) {
            maker.can.forEach(function (can) {
                if (can.kind === root.kind)
                    found.push({ key: maker.id + "/" + can.model, maker: maker, can: can,
                                 label: maker.here ? qsTr("%1, on this device").arg(can.name)
                                      : can.name !== "" ? qsTr("%1 by %2").arg(can.name).arg(maker.name) : ModelText.service(maker.id, maker.name) })
            })
        })
        return found
    }
    property string wantedWay: ""
    readonly property int wayIndex: Math.max(0, ways.findIndex(function (way) { return way.key === root.wantedWay }))
    readonly property var way: ways.length > 0 ? ways[wayIndex] : null
    property string prompt: ""
    property string voice: ""
    property string shape: ""
    property int seconds: 0
    readonly property string chosenVoice: {
        if (way === null || kind !== "voice_over")
            return ""
        var known = way.can.voices.some(function (one) { return one.name === root.voice })
        return known || way.can.voices.length === 0 ? voice : way.can.voices[0].name
    }
    readonly property string chosenShape: way === null || way.can.shapes.length === 0 ? ""
            : way.can.shapes.indexOf(shape) >= 0 ? shape : way.can.shapes[0]
    readonly property int chosenSeconds: way === null || way.can.seconds === null ? 0
            : Format.clamp(seconds > 0 ? seconds : kind === "music" ? 30 : 5, way.can.seconds[0], way.can.seconds[1])

    property bool cutout: false
    readonly property bool canCutOut: way !== null && kind === "picture" && way.can.tasks.indexOf("cutout") >= 0
    // pictures that show what something should look like
    property var likes: []
    readonly property var chosenLikes: way === null || kind !== "picture" ? [] : likes.filter(function (id) {
        return root.pictures.some(function (asset) { return String(asset.id) === id })
    }).slice(0, way.can.references)

    readonly property var asked: {
        if (way === null)
            return null
        var wish = { kind: kind, prompt: words.text.trim() }
        if (way.can.model !== "")
            wish.model = way.can.model
        if (chosenVoice !== "")
            wish.voice = chosenVoice
        if (chosenShape !== "")
            wish.shape = chosenShape
        if (chosenSeconds > 0)
            wish.seconds = chosenSeconds
        if (way.can.style && style.text.trim() !== "")
            wish.style = style.text.trim()
        if (canCutOut && cutout)
            wish.task = "cutout"
        var given = { maker: way.maker.id, wish: wish }
        if (kind === "picture" && (design !== "" || chosenLikes.length > 0)) {
            given.site = { references: chosenLikes.map(Number) }
            if (design !== "")
                given.site.clip = Number(design)
        }
        return given
    }
    // what the assistant says to that: {cents, sent}, or {problem}
    property var answer: ({ problem: "" })
    readonly property bool canMake: answer.problem === undefined
    onAskedChanged: price.restart()
    onMakingChanged: price.restart()
    Timer { id: price; interval: 200; onTriggered: root.look() }
    function look() {
        answer = asked !== null && asked.wish.prompt !== "" ? run("price_making", asked).result || { problem: "" } : { problem: "" }
    }
    function make() {
        // the price that is shown is the one that was worked out for these very words
        look()
        if (canMake)
            makeRequested(Object.assign({ cents: answer.cents }, asked))
    }

    component Label: Txt {
        Layout.fillWidth: true
        muted: true
        small: true
        font.weight: Font.Medium
    }
    component Hint: Txt {
        Layout.fillWidth: true
        small: true
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.space2

        EmptyState {
            visible: root.way === null
            Layout.fillWidth: true
            icon: "brain"
            title: qsTr("Make what you did not film")
            hint: qsTr("Pictures and voices with a model on this device, or also music, sounds and videos with your own account at a service.")
            Btn {
                text: qsTr("Choose how")
                variant: "primary"
                onActivated: root.setupRequested()
            }
        }

        Dropdown {
            visible: root.way !== null
            Layout.fillWidth: true
            name: qsTr("What to make")
            model: root.kinds.map(function (kind) { return { value: kind, label: root.labels[kind] } })
            selection: root.kinds.indexOf(root.kind)
            onPicked: (index, value) => root.wantedKind = value
        }
        Dropdown {
            visible: root.way !== null
            Layout.fillWidth: true
            name: qsTr("Who makes it")
            model: root.ways.map(function (way) { return { value: way.key, label: way.label } })
            selection: root.wayIndex
            onPicked: (index, value) => root.wantedWay = value
        }
        TextBox {
            id: words
            visible: root.way !== null
            Layout.fillWidth: true
            name: root.kind === "voice_over" ? qsTr("Words to speak") : qsTr("Description")
            placeholderText: root.hints[root.kind] || ""
            placeholderTextColor: Theme.muted
            follows: root.prompt
            onCommitted: text => root.prompt = text
        }
        Dropdown {
            visible: root.kind === "voice_over" && root.way !== null && root.way.can.voices.length > 0
            Layout.fillWidth: true
            name: qsTr("Voice")
            model: root.way === null ? [] : root.way.can.voices.map(function (one) { return { value: one.name, label: ModelText.voice(one) } })
            selection: root.way === null ? -1 : root.way.can.voices.findIndex(function (one) { return one.name === root.chosenVoice })
            onPicked: (index, value) => root.voice = value
        }
        Field {
            visible: root.kind === "voice_over" && root.way !== null && root.way.can.voices.length === 0
            Layout.fillWidth: true
            name: qsTr("Name of the voice")
            placeholder: qsTr("Name of the voice, if it needs one")
            onEdited: text => root.voice = text.trim()
        }
        Field {
            id: style
            visible: root.way !== null && root.way.can.style
            Layout.fillWidth: true
            name: qsTr("How to speak")
            placeholder: qsTr("How to speak, such as calm and slow")
            onEdited: price.restart()
        }
        Segmented {
            visible: root.way !== null && root.way.can.shapes.length > 1
            Layout.fillWidth: true
            name: qsTr("Shape")
            model: root.way === null ? [] : root.way.can.shapes.map(function (one) { return { value: one, label: root.shapeLabels[one] } })
            selection: root.way === null ? 0 : root.way.can.shapes.indexOf(root.chosenShape)
            onPicked: (index, value) => root.shape = value
        }
        Toggle {
            visible: root.canCutOut
            Layout.fillWidth: true
            text: qsTr("One thing without a background")
            follows: root.cutout
            onToggled: on => root.cutout = on
        }
        Btn {
            id: likeButton
            visible: root.kind === "picture" && root.way !== null && root.way.can.references > 0 && root.pictures.length > 0
            Layout.fillWidth: true
            icon: "image"
            text: root.chosenLikes.length === 0 ? qsTr("Show what it should look like") : qsTr("%n picture(s) show what it should look like", "", root.chosenLikes.length)
            onActivated: likeMenu.openAt(likeButton)
            PopupMenu {
                id: likeMenu
                name: qsTr("Pictures that show what it should look like")
                model: root.pictures.map(function (asset) {
                    return { id: String(asset.id), label: asset.name, icon: root.chosenLikes.indexOf(String(asset.id)) >= 0 ? "check" : "image" }
                })
                onTriggered: (index, entry) => {
                    var on = root.chosenLikes.indexOf(entry.id) < 0
                    root.likes = root.chosenLikes.filter(function (id) { return id !== entry.id }).concat(on ? [entry.id] : [])
                }
            }
        }
        RowLayout {
            visible: root.chosenSeconds > 0
            Layout.fillWidth: true
            Label { text: qsTr("Length in seconds") }
            NumberField {
                name: qsTr("Length in seconds")
                from: root.way !== null && root.way.can.seconds ? root.way.can.seconds[0] : 1
                to: root.way !== null && root.way.can.seconds ? root.way.can.seconds[1] : 1
                follows: root.chosenSeconds
                onEdited: value => root.seconds = Math.round(value)
            }
        }

        Hint {
            visible: root.canMake && root.answer.pictures > 0
            text: qsTr("You see the pictures and are asked before they are sent.")
        }
        Hint {
            visible: root.way !== null && root.answer.problem !== ""
            text: !root.canMake ? Format.told(root.answer.problem)
                  : root.way !== null && root.way.maker.here ? qsTr("Made on this device. Nothing is sent and it costs nothing.")
                  : root.answer.cents === 0 ? qsTr("The words go to %1.").arg(root.way !== null ? ModelText.service(root.way.maker.id, root.way.maker.name) : "")
                  : qsTr("The words go to %1, which charges your account about $%2.").arg(root.way !== null ? ModelText.service(root.way.maker.id, root.way.maker.name) : "").arg((root.answer.cents / 100).toFixed(2))
            color: root.canMake ? Theme.muted : Theme.danger
        }
        Btn {
            visible: root.way !== null
            Layout.fillWidth: true
            variant: "primary"
            icon: "sparkles"
            enabled: root.canMake
            text: root.canMake && root.answer.cents > 0 ? qsTr("Make it for about $%1").arg((root.answer.cents / 100).toFixed(2)) : qsTr("Make it")
            onActivated: root.make()
        }

        Repeater {
            model: root.making.jobs
            ColumnLayout {
                id: job
                required property var modelData
                readonly property bool runs: ["running", "stopping", "asking"].indexOf(modelData.state) >= 0
                readonly property bool placed: (modelData.layers || []).length > 0
                Layout.fillWidth: true
                spacing: Theme.space1
                Txt {
                    Layout.fillWidth: true
                    text: qsTr("%1: %2").arg(root.labels[job.modelData.kind]).arg(job.modelData.words)
                    textFormat: Text.PlainText
                }
                Progress {
                    visible: job.runs
                    Layout.fillWidth: true
                    label: job.modelData.state === "stopping" ? qsTr("Stopping") : job.modelData.state === "asking" ? qsTr("Waits for your answer") : qsTr("Making it")
                    indeterminate: typeof job.modelData.done !== "number"
                    value: job.modelData.done || 0
                    cancellable: job.modelData.state === "running" || job.modelData.state === "asking"
                    onCanceled: root.run("dismiss_making", { job: job.modelData.id })
                }
                Hint {
                    visible: job.modelData.state === "failed"
                    text: job.modelData.state === "failed" ? qsTr("It did not work. %1.").arg(Format.told(job.modelData.error)) : ""
                    color: Theme.danger
                }
                Hint {
                    visible: job.modelData.state === "done" && !!job.modelData.note
                    text: job.modelData.note ? qsTr("Good to know: %1.").arg(Format.told(job.modelData.note)) : ""
                }
                RowLayout {
                    visible: !job.runs
                    Layout.fillWidth: true
                    Btn {
                        visible: job.modelData.state === "done" && job.modelData.kind === "picture" && root.design !== "" && !job.placed
                        text: qsTr("Add to design")
                        name: qsTr("Add %1 to the design").arg(job.modelData.words)
                        icon: "plus"
                        onActivated: root.assetPlaced(job.modelData.asset)
                    }
                    Txt {
                        visible: job.modelData.state === "done" && job.placed
                        text: qsTr("In the design")
                        muted: true
                    }
                    Btn {
                        visible: job.modelData.state === "done" && root.design === ""
                        text: qsTr("Add to timeline")
                        name: qsTr("Add %1 to the timeline").arg(job.modelData.words)
                        icon: "plus"
                        onActivated: root.assetAdded(job.modelData.asset)
                    }
                    Item { Layout.fillWidth: true }
                    IconBtn {
                        icon: "x"
                        name: qsTr("Take %1 off this list").arg(job.modelData.words)
                        onActivated: root.run("dismiss_making", { job: job.modelData.id })
                    }
                }
            }
        }
        Repeater {
            model: root.making.notes
            Hint { required property string modelData; text: Format.told(modelData); color: Theme.danger }
        }
        Btn {
            visible: root.making.notes.length > 0
            variant: "ghost"
            text: qsTr("I have read this")
            onActivated: root.run("forget_making_notes", {})
        }
        Btn {
            visible: root.way !== null
            Layout.fillWidth: true
            variant: "ghost"
            icon: "settings"
            text: qsTr("Models and services")
            onActivated: root.setupRequested()
        }
    }
}
