import QtQuick
import QtQuick.Layouts

// Changing the selected picture with a model, or making one for an empty box: what to do, the words, who does
// it, and the answers to choose from. The arrow keys go through them.
// Properties: remake (the session's `graphic.remake`), mark (its `graphic.mark`), node and clip (their ids),
//   making (the published JSON), run (the assistant's action), marking ({ with, size, erase }), extend (left, top,
//   right, bottom in units of the graphic, or null), box and room (the layer and the design, in the same units:
//   { x, y, width, height } from the upper left, and [width, height]).
// Signals: ran(action, args), makeRequested(asked), setupRequested(), markingPicked(marking), extendPicked(sides).
ColumnLayout {
    id: root
    property var remake: null
    property var mark: null
    property var node: null
    property var clip: null
    property var making: ({ makers: [], jobs: [] })
    property var run: function (action, args) { return ({ ok: false }) }
    property var marking: ({ "with": "frame", size: 60, erase: false })
    property var extend: null
    property var box: null
    property var room: [0, 0]
    signal ran(string action, var args)
    signal makeRequested(var asked)
    signal setupRequested
    signal markingPicked(var marking)
    signal extendPicked(var sides)
    spacing: Theme.space2

    readonly property bool empty: remake !== null && remake.empty
    readonly property var results: remake !== null ? remake.results : []
    readonly property int shownAt: results.findIndex(function (own) { return own.shown })
    property string task: ""
    // the same as before, from the picture before
    property bool again: false
    readonly property string doing: empty ? (alone ? "cutout" : "new") : again ? remake.task : task
    property bool alone: true
    property bool around: false
    property int count: 1
    property string words: ""
    readonly property var labels: ({
        change: qsTr("Change"), fill: qsTr("Fill or remove a part"), extend: qsTr("Extend at the edges"),
        enlarge: qsTr("Enlarge"), split: qsTr("Take apart into layers")
    })
    readonly property var hints: ({
        "new": qsTr("Describe what comes here"), cutout: qsTr("Describe what comes here"), change: qsTr("Say what changes, such as: make it dusk"),
        fill: qsTr("Say what comes there. Leave it empty to remove what is there"), extend: qsTr("Say what is there, or leave it empty"),
        enlarge: qsTr("Anything to look out for? It can stay empty"), split: qsTr("Say which things get a layer, or leave it empty")
    })
    readonly property var buttons: ({
        "new": qsTr("Make it"), cutout: qsTr("Make it"), change: qsTr("Change it"), fill: words.trim() === "" ? qsTr("Remove it") : qsTr("Fill it"),
        extend: qsTr("Extend it"), enlarge: qsTr("Enlarge it"), split: qsTr("Take it apart")
    })
    onNodeChanged: {
        task = ""
        again = false
        words = ""
        extendPicked(null)
    }
    onMarkChanged: if (mark !== null && doing !== "fill") choose("fill")
    function choose(wanted) {
        if (task === "fill" && wanted !== "fill")
            ran("close_mark", {})
        if (wanted === "fill" && mark === null)
            ran("open_mark", {})
        extendPicked(wanted === "extend" ? [0, 0, 0, 0] : null)
        again = false
        task = wanted
    }
    function repeat() {
        choose("")
        again = true
        words = remake.words
    }
    function show(at) {
        if (at >= 0 && at < results.length)
            ran("show_result", { node: root.node, asset: results[at].asset })
    }

    // who can do it: [{ key, maker, can, label }]
    readonly property var ways: {
        var found = []
        making.makers.forEach(function (maker) {
            maker.can.forEach(function (can) {
                if (can.kind === "picture" && can.tasks.indexOf(root.doing) >= 0)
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
    readonly property bool canLookAround: way !== null && way.can.references > 0
    readonly property bool several: doing !== "enlarge" && doing !== "split"
    readonly property bool complete: again || (doing === "fill" ? mark !== null && mark.strokes.length > 0
            : doing === "extend" ? extend !== null && extend.some(function (side) { return side > 0 })
            : doing === "enlarge" || doing === "split" || words.trim() !== "")
    readonly property var asked: {
        if (way === null || doing === "" || node === null)
            return null
        var wish = { kind: "picture", task: doing, prompt: words.trim() }
        if (way.can.model !== "")
            wish.model = way.can.model
        var site = { clip: Number(clip), layer: Number(node) }
        if (again)
            site.again = true
        else if (doing === "fill")
            site.marked = true
        else if (doing === "extend")
            site.extend = extend
        if (empty && around && canLookAround)
            site.around = true
        return { maker: way.maker.id, wish: wish, site: site, count: several ? count : 1 }
    }
    readonly property var job: making.jobs.filter(function (job) { return root.node !== null && job.layer === root.node })[0] || null
    readonly property bool runs: job !== null && ["running", "stopping", "asking"].indexOf(job.state) >= 0

    component Hint: Txt {
        Layout.fillWidth: true
        small: true
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    // ---- the answers
    Item {
        id: strip
        visible: root.results.length > 1
        Layout.fillWidth: true
        implicitHeight: list.height + Theme.space1 * 2
        activeFocusOnTab: true
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Pictures to choose from, %1 of %2").arg(root.shownAt + 1).arg(root.results.length)
        Keys.onLeftPressed: root.show(root.shownAt - 1)
        Keys.onRightPressed: root.show(root.shownAt + 1)
        FocusRing { visible: strip.activeFocus }
        ListView {
            id: list
            y: Theme.space1
            width: parent.width
            height: Theme.hitMinTouch * 1.5
            orientation: ListView.Horizontal
            spacing: Theme.space1
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.results
            currentIndex: root.shownAt
            highlightMoveDuration: Theme.durationFast
            delegate: Interactive {
                id: answer
                required property var modelData
                required property int index
                width: list.height
                height: list.height
                name: modelData.original ? qsTr("The original") : qsTr("Picture %1: %2").arg(index + 1).arg(modelData.words)
                Accessible.role: Accessible.RadioButton
                Accessible.name: name
                Accessible.checked: modelData.shown
                onActivated: {
                    strip.forceActiveFocus()
                    root.show(index)
                }
                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusSmall
                    color: Theme.field
                    border.width: answer.modelData.shown ? Theme.focusWidth : Theme.borderWidth
                    border.color: answer.modelData.shown ? Theme.accent : Theme.outline
                    Image {
                        anchors.fill: parent
                        anchors.margins: Theme.focusWidth
                        source: answer.modelData.file !== "" ? Format.fileUrl(answer.modelData.file) : ""
                        sourceSize.width: Math.round(width * 2)
                        fillMode: Image.PreserveAspectFit
                        autoTransform: true
                        asynchronous: true
                    }
                    Rectangle {
                        visible: answer.modelData.original
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.margins: Theme.focusWidth
                        height: label.implicitHeight
                        color: Theme.scrim
                        Txt { id: label; width: parent.width; text: qsTr("Original"); small: true; horizontalAlignment: Text.AlignHCenter }
                    }
                }
            }
        }
    }
    Hint {
        visible: root.results.length > 1
        text: root.shownAt >= 0 && root.results[root.shownAt].words !== "" ? qsTr("“%1”").arg(root.results[root.shownAt].words) : qsTr("The picture as it was.")
    }

    // ---- what to do
    Txt {
        Layout.fillWidth: true
        text: root.empty ? qsTr("Make a picture for this box") : qsTr("With a model")
        font.weight: Font.Medium
    }
    Flow {
        visible: !root.empty
        Layout.fillWidth: true
        spacing: Theme.space1
        Repeater {
            model: ["change", "fill", "extend", "enlarge", "split"]
            Chip {
                required property string modelData
                text: root.labels[modelData]
                selected: root.task === modelData && !root.again
                onActivated: root.choose(root.task === modelData ? "" : modelData)
            }
        }
        Chip {
            visible: root.remake !== null && root.remake.task !== "" && ["new", "cutout"].indexOf(root.remake.task) < 0
            text: qsTr("Again, or a bit different")
            selected: root.again
            onActivated: root.again ? root.choose("") : root.repeat()
        }
    }
    Hint {
        visible: !root.empty && root.task === "" && root.remake !== null && root.remake.stretched > 1.5
        text: qsTr("It is shown larger than its %1 × %2 pixels. Enlarging gives it more.").arg(root.remake ? root.remake.size[0] : 0).arg(root.remake ? root.remake.size[1] : 0)
    }

    // ---- where
    ColumnLayout {
        visible: root.doing === "fill" && !root.again
        Layout.fillWidth: true
        spacing: Theme.space2
        Segmented {
            Layout.fillWidth: true
            name: qsTr("How to mark")
            model: [{ value: "frame", label: qsTr("Frame") }, { value: "line", label: qsTr("Around it") }, { value: "brush", label: qsTr("Brush") }]
            selection: ["frame", "line", "brush"].indexOf(root.marking["with"])
            onPicked: (index, value) => root.markingPicked(Object.assign({}, root.marking, { "with": value }))
        }
        StackedSlider {
            visible: root.marking["with"] === "brush"
            Layout.fillWidth: true
            label: qsTr("Size")
            from: 1
            to: 500
            step: 1
            decimals: 0
            defaultValue: 60
            follows: root.marking.size
            onMoved: v => root.markingPicked(Object.assign({}, root.marking, { size: v }))
        }
        Toggle {
            Layout.fillWidth: true
            text: qsTr("Take away from it")
            follows: root.marking.erase
            onToggled: on => root.markingPicked(Object.assign({}, root.marking, { erase: on }))
        }
        Flow {
            Layout.fillWidth: true
            spacing: Theme.space1
            Btn { text: qsTr("Choose a thing"); icon: "lasso-select"; onActivated: root.ran("open_pick", {}) }
            Btn { text: qsTr("One step back"); icon: "undo-2"; enabled: root.mark !== null && root.mark.strokes.length > 0; onActivated: root.ran("mark_back", {}) }
        }
        Hint {
            visible: root.mark === null || root.mark.strokes.length === 0
            text: qsTr("Mark the whole thing on the picture, with a bit of room around it.")
        }
    }
    ColumnLayout {
        visible: root.doing === "extend" && !root.again && root.extend !== null
        Layout.fillWidth: true
        spacing: Theme.space2
        Repeater {
            model: [qsTr("Left"), qsTr("Top"), qsTr("Right"), qsTr("Bottom")]
            RowLayout {
                id: side
                required property string modelData
                required property int index
                Layout.fillWidth: true
                Txt { text: side.modelData; Layout.fillWidth: true }
                NumberField {
                    name: qsTr("Add at this side: %1").arg(side.modelData)
                    from: 0
                    to: 4000
                    step: 10
                    follows: root.extend !== null ? Math.round(root.extend[side.index]) : 0
                    onEdited: value => {
                        var sides = root.extend.slice()
                        sides[side.index] = value
                        root.extendPicked(sides)
                    }
                }
            }
        }
        Btn {
            visible: root.box !== null
            Layout.fillWidth: true
            text: qsTr("As far as the design goes")
            icon: "maximize"
            onActivated: {
                var box = root.box
                root.extendPicked([box.x, box.y, root.room[0] - box.x - box.width, root.room[1] - box.y - box.height].map(function (own) { return Math.max(0, own) }))
            }
        }
        Hint { text: qsTr("Or pull the edges on the picture.") }
    }
    Toggle {
        visible: root.empty
        Layout.fillWidth: true
        text: qsTr("Without a background")
        follows: root.alone
        onToggled: on => root.alone = on
    }
    Toggle {
        visible: root.empty && root.canLookAround
        Layout.fillWidth: true
        text: qsTr("Fit it to what is around it")
        follows: root.around
        onToggled: on => root.around = on
    }

    // ---- the words, who, and how many
    TextBox {
        visible: root.doing !== "" && root.way !== null
        Layout.fillWidth: true
        name: qsTr("Description")
        placeholderText: root.hints[root.doing] || ""
        placeholderTextColor: Theme.muted
        follows: root.words
        onTextChanged: root.words = text
    }
    Dropdown {
        visible: root.doing !== "" && root.ways.length > 1
        Layout.fillWidth: true
        name: qsTr("Who makes it")
        model: root.ways.map(function (way) { return { value: way.key, label: way.label } })
        selection: root.wayIndex
        onPicked: (index, value) => root.wantedWay = value
    }
    Hint {
        visible: root.doing !== "" && root.way !== null && root.several
        text: qsTr("How many to choose from")
    }
    Segmented {
        visible: root.doing !== "" && root.way !== null && root.several
        Layout.fillWidth: true
        name: qsTr("How many to choose from")
        model: [1, 2, 3, 4].map(function (n) { return { value: n, label: String(n) } })
        selection: root.count - 1
        onPicked: (index, value) => root.count = value
    }
    Progress {
        visible: root.runs
        Layout.fillWidth: true
        label: root.job === null ? "" : root.job.state === "stopping" ? qsTr("Stopping") : root.job.state === "asking" ? qsTr("Waits for your answer") : qsTr("Making it. You can go on working.")
        indeterminate: root.job === null || typeof root.job.done !== "number"
        value: root.job !== null && root.job.done ? root.job.done : 0
        cancellable: root.job !== null && root.job.state !== "stopping"
        onCanceled: root.run("dismiss_making", { job: root.job.id })
    }
    Hint {
        visible: root.job !== null && root.job.state === "failed"
        text: root.job !== null && root.job.state === "failed" ? qsTr("It did not work. %1.").arg(Format.told(root.job.error)) : ""
        color: Theme.danger
    }
    MakeButton {
        visible: root.doing !== "" && root.way !== null
        Layout.fillWidth: true
        asked: root.asked
        way: root.way
        prompts: root.complete
        text: root.buttons[root.doing] || ""
        making: root.making
        run: root.run
        onMakeRequested: asked => root.makeRequested(asked)
    }
    ColumnLayout { // nothing is missing without a word about what it needs
        visible: root.doing !== "" && root.way === null
        Layout.fillWidth: true
        spacing: Theme.space2
        Hint {
            text: root.empty ? qsTr("This needs a model for pictures: one on this device, or your own account at a service.")
                             : qsTr("This needs a model that takes pictures. With a service, you also have to allow there that pictures are sent. You are asked each time.")
        }
        Btn {
            Layout.fillWidth: true
            text: qsTr("Choose how")
            icon: "settings"
            onActivated: root.setupRequested()
        }
    }
}
