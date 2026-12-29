import QtQuick
import QtQuick.Controls

// The conversation with the agent: messages, steps and cards over the composer, or what is missing
// before the agent can work. Properties: store (ChatStore), status and settings (the published
// JSON), run (the assistant's action). Signals: setupRequested(), changesRequested(turn),
// linkRequested(address). It stays at the end while the user is there, and leaves the user alone
// who scrolled up.
Item {
    id: root
    property var store: null
    property var status: ({ ready: "no_provider", working: false, waiting: [], chips: [], conversations: [] })
    property var settings: ({})
    property var run: function (action, args) { return ({ ok: false }) }
    property bool atEnd: true
    property string compared: ""
    readonly property bool ready: status.ready === "ready"
    // what the user's own agent reports about itself; null for a provider's model
    readonly property var ownAgent: status.own_agent || null
    readonly property var missing: ChatText.setup[status.ready === "no_key" && settings.service === "chat_gpt" ? "no_sign_in" : status.ready] || null
    readonly property alias composer: composer
    readonly property alias list: list
    readonly property bool empty: list.count === 0
    property bool projectEmpty: false
    signal mediaRequested
    signal skillsRequested
    signal briefRequested
    readonly property var skillList: settings.skills ? settings.skills.list : []
    readonly property int unread: skillList.filter(function (skill) { return skill.state === "untrusted" }).length
    signal setupRequested
    signal changesRequested(string turn)
    signal checkRequested
    property bool canDictate: false
    property var dictation: ({ state: "idle" })
    signal dictationToggled(bool on)
    signal dictationTaken
    signal linkRequested(string address)
    signal fileOpened(string path)
    signal helperRequested(string name)
    signal versionsRequested(int ask)
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Chat")

    function call(action, args) {
        var result = run(action, args)
        if (action === "compare" && result.ok)
            compared = args.turn || ""
        return result
    }
    function follow() {
        if (atEnd)
            list.positionViewAtEnd()
    }

    Item {
        id: head
        width: parent.width
        height: Theme.controlHeight
        Txt {
            anchors.left: parent.left
            anchors.right: conversations.left
            anchors.verticalCenter: parent.verticalCenter
            text: {
                var all = root.status.conversations || []
                for (var i = 0; i < all.length; i++)
                    if (all[i].id === root.status.conversation)
                        return all[i].title
                return qsTr("New conversation")
            }
            textFormat: Text.PlainText
            muted: true
        }
        IconBtn {
            id: conversations
            anchors.right: about.left
            icon: "list-checks"
            name: qsTr("Conversations of this project")
            enabled: !root.status.working && (root.status.conversations || []).length > 0
            onActivated: menu.openAt(conversations)
        }
        IconBtn {
            id: about
            anchors.right: fresh.left
            icon: "target"
            name: qsTr("Brief")
            onActivated: root.briefRequested()
        }
        IconBtn {
            id: know
            anchors.right: options.left
            icon: "file-text"
            name: qsTr("Skills")
            onActivated: root.skillsRequested()
        }
        IconBtn {
            id: fresh
            anchors.right: know.left
            icon: "plus"
            name: qsTr("New conversation")
            enabled: !root.status.working && !root.empty
            onActivated: root.call("new_conversation", {})
        }
        IconBtn {
            id: options
            anchors.right: parent.right
            icon: "settings"
            name: qsTr("AI settings")
            onActivated: root.setupRequested()
        }
    }
    PopupMenu {
        id: menu
        name: qsTr("Conversations")
        model: {
            var out = []
            var all = root.status.conversations || []
            for (var i = 0; i < all.length; i++)
                out.push({ label: all[i].title || qsTr("Without a title"), icon: "", id: all[i].id, checked: all[i].id === root.status.conversation ? true : undefined })
            if (root.status.conversation && !root.empty)
                out.push({ separator: true }, { label: qsTr("Delete this conversation"), icon: "trash", danger: true, remove: true })
            return out
        }
        onTriggered: (index, entry) => entry.remove ? root.call("delete_conversation", { id: root.status.conversation })
                                                    : root.call("open_conversation", { id: entry.id })
    }
    ListView {
        id: list
        anchors.top: head.bottom
        anchors.bottom: below.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.topMargin: Theme.space1
        anchors.bottomMargin: Theme.space2
        clip: true
        visible: !root.empty
        model: root.store ? root.store.rows : null
        spacing: Theme.space2
        boundsBehavior: Flickable.StopAtBounds
        reuseItems: false
        cacheBuffer: Theme.rowTall * 4
        activeFocusOnTab: true
        keyNavigationEnabled: false
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Messages")
        ScrollBar.vertical: ThemedScrollBar {}
        delegate: ChatRow {
            width: list.width - Theme.space2
            run: root.call
            comparing: root.status.comparing ? root.compared : ""
            working: root.status.working
            drafts: root.status.drafts || []
            offer: root.status.offer || null
            onVersionsRequested: ask => root.versionsRequested(ask)
            looking: root.status.looking === undefined ? null : root.status.looking
            onHelperRequested: name => root.helperRequested(name)
            onChangesRequested: turn => root.changesRequested(turn)
            onCheckRequested: root.checkRequested()
            onLinkRequested: address => root.linkRequested(address)
            onFileOpened: path => root.fileOpened(path)
        }
        onMovementEnded: root.atEnd = atYEnd
        onContentHeightChanged: Qt.callLater(root.follow)
        onHeightChanged: Qt.callLater(root.follow)
        Keys.onPressed: event => {
            var step = event.key === Qt.Key_PageDown ? height : event.key === Qt.Key_PageUp ? -height
                     : event.key === Qt.Key_Down ? Theme.rowTall : event.key === Qt.Key_Up ? -Theme.rowTall : 0
            if (event.key === Qt.Key_End) positionViewAtEnd()
            else if (event.key === Qt.Key_Home) positionViewAtBeginning()
            else if (step !== 0) contentY = Format.clamp(contentY + step, originY, originY + Math.max(0, contentHeight - height))
            else return
            root.atEnd = atYEnd
            event.accepted = true
        }
        FocusRing { visible: list.activeFocus; inset: -1 }
    }
    EmptyState {
        anchors.fill: list
        visible: root.empty
        icon: "bot"
        title: root.missing ? root.missing.title : (root.projectEmpty ? qsTr("What do you want to make?") : qsTr("What do you want to change?"))
        hint: root.missing ? root.missing.hint : root.projectEmpty ? qsTr("Add your videos, then say what they should become.") : qsTr("Try “cut the pauses”, “add captions” or “make a 30 second version”. Every turn can be undone.")
        Btn {
            visible: root.missing !== null
            text: root.missing ? root.missing.action : ""
            variant: "primary"
            onActivated: root.setupRequested()
        }
        Btn {
            visible: root.missing === null && root.projectEmpty
            text: qsTr("Add media")
            icon: "folder-plus"
            variant: "primary"
            onActivated: root.mediaRequested()
        }
    }
    Column {
        id: below
        anchors.bottom: parent.bottom
        width: parent.width
        spacing: Theme.space1
        Btn {
            visible: root.ready && root.unread > 0
            width: parent.width
            variant: "ghost"
            text: root.unread === 1 ? qsTr("This project brings a skill. Read it") : qsTr("This project brings %n skills. Read them", "", root.unread)
            onActivated: root.skillsRequested()
        }
        Btn {
            visible: root.missing !== null && !root.empty
            width: parent.width
            text: root.missing ? root.missing.title : ""
            onActivated: root.setupRequested()
        }
        Txt {
            visible: root.ready && root.status.resting === true
            width: parent.width
            text: qsTr("This device is warm or saves power. Looking through your footage ahead of time waits.")
            muted: true
            small: true
            wrapMode: Text.Wrap
            maximumLineCount: 3
        }
        // the last request was cut off, by the user, an error or the end of the app
        Item {
            visible: root.ready && !!root.status.unfinished
            width: parent.width
            height: Math.max(stopped.implicitHeight, Theme.controlHeight)
            Txt {
                id: stopped
                anchors.left: parent.left
                anchors.right: goOn.left
                anchors.rightMargin: Theme.space2
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Not finished: %1").arg(root.status.unfinished || "")
                textFormat: Text.PlainText
                muted: true
                wrapMode: Text.Wrap
                maximumLineCount: 2
            }
            Btn {
                id: goOn
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Continue")
                Accessible.description: qsTr("An answer that was cut off is asked for again and may be billed again")
                onActivated: root.call("send", { text: qsTr("Continue") })
            }
        }
        Txt {
            visible: !!root.status.notice
            width: parent.width
            text: root.status.notice || ""
            textFormat: Text.PlainText
            muted: true
            small: true
            wrapMode: Text.Wrap
            maximumLineCount: 4
        }
        ChatComposer {
            id: composer
            width: parent.width
            working: root.status.working === true
            ready: root.ready
            chips: root.status.chips || []
            waiting: root.status.waiting || []
            skills: [{ call: "login", description: qsTr("Choose a provider, sign in or change the key") }]
                    .concat(root.skillList.filter(function (skill) { return skill.state === "on" }), root.ownAgent !== null ? root.ownAgent.commands : [])
            text: root.store ? root.store.draft : ""
            onTextChanged: if (root.store) root.store.draft = text
            onSent: (text, without) => {
                // reframe's own command; nothing goes to a model
                if (text === "/login") {
                    root.setupRequested()
                    return
                }
                root.atEnd = true
                var result = root.call("send", { text: text, without: without })
                if (!result.ok)
                    composer.text = text
            }
            canDictate: root.canDictate
            dictation: root.dictation
            onDictationToggled: on => root.dictationToggled(on)
            onDictationTaken: root.dictationTaken()
            find: function (typed) {
                var got = root.call("find", { text: typed })
                return got.ok ? got.result.things : []
            }
            onStopped: root.call("stop", {})
            onMediaRequested: root.mediaRequested()
            onTakenBack: (id, text) => {
                if (root.call("take_back", { id: id }).result.taken)
                    composer.text = text
            }
        }
        Item {
            width: parent.width
            height: Theme.controlHeight
            Segmented {
                id: mode
                anchors.left: parent.left
                name: qsTr("What the agent may do")
                model: [{ value: "plan", label: qsTr("Plan") }, { value: "edit", label: qsTr("Edit") }, { value: "ask", label: qsTr("Ask first") }]
                selection: ["plan", "edit", "ask"].indexOf(root.status.mode)
                onPicked: (index, value) => root.call("set_mode", { mode: value })
            }
            Dropdown {
                id: picker
                // the provider's list is fetched when somebody wants to choose
                readonly property var known: root.settings.models || []
                readonly property var chosen: root.settings.model || null
                visible: root.ready && !root.settings.agent
                anchors.left: mode.right
                anchors.leftMargin: Theme.space2
                anchors.right: parent.right
                name: qsTr("Model")
                placeholder: chosen ? chosen.name : qsTr("Choose a model")
                model: known.map(function (m) { return { value: m.id, label: m.name } })
                selection: known.findIndex(function (m) { return picker.chosen !== null && m.id === picker.chosen.id })
                onActivated: if (known.length === 0) root.call("test", {})
                onPicked: (index, value) => root.call("choose_model", { model: value })
            }
        }
        Flow {
            visible: root.ownAgent !== null && root.ownAgent.settings.length > 0
            width: parent.width
            spacing: Theme.space1
            Accessible.role: Accessible.Grouping
            Accessible.name: root.ownAgent !== null ? qsTr("Settings of %1").arg(root.ownAgent.name) : ""
            Repeater {
                model: root.ownAgent !== null ? root.ownAgent.settings : []
                Dropdown {
                    required property var modelData
                    width: Math.min(below.width, Theme.controlHeight * 5)
                    name: modelData.name
                    placeholder: modelData.name
                    model: modelData.choices
                    selection: modelData.choices.findIndex(function (choice) { return choice.value === modelData.current })
                    onPicked: (index, value) => root.call("set_agent_option", { id: modelData.id, value: value })
                }
            }
        }
        Item {
            visible: root.status.tokens > 0
            width: parent.width
            height: Theme.space4
            Txt {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                text: root.status.tokens > 0 ? qsTr("%1k tokens").arg(Math.max(1, Math.round(root.status.tokens / 1000)))
                      + (ChatText.cost(root.status.cost) !== "" ? " · " + ChatText.cost(root.status.cost) : "")
                      + (LayoutClass.touchPrimary && root.status.traffic > 0 ? " · " + ChatText.data(root.status.traffic) : "") : ""
                muted: true
                small: true
            }
        }
    }
}
