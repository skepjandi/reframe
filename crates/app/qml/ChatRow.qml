import QtQuick

// One entry of the chat, by its kind. Properties: entry (its JSON), comparing (the turn that is
// compared, or ""), working, drafts (numbers of those that wait), looking (the one that is shown),
// offer (the versions to choose from, or null).
// `run(action, arguments)` is the assistant's action.
Item {
    id: root
    required property string entry
    property var run: function (action, args) { return ({ ok: false }) }
    property string comparing: ""
    property bool working: false
    property var drafts: []
    property var offer: null
    signal versionsRequested(int ask)
    property var looking: null
    readonly property var item: JSON.parse(entry)
    readonly property string kind: item.kind || ""
    signal changesRequested(string turn)
    signal checkRequested
    signal linkRequested(string address)
    signal fileOpened(string path)
    signal helperRequested(string name)

    implicitHeight: content.item ? content.item.implicitHeight : 0
    Loader {
        id: content
        width: parent.width
        sourceComponent: ({ user: user, answer: answer, thought: thought, step: step, plan: plan, helper: helper, proposal: proposal, ask: ask,
                            end: end, note: note })[root.kind] || null
    }
    Component {
        id: user
        Item {
            implicitHeight: bubble.height
            Rectangle {
                id: bubble
                anchors.right: parent.right
                width: Math.min(parent.width * 0.85, words.implicitWidth + 2 * Theme.pad)
                height: words.implicitHeight + 2 * Theme.space2
                radius: Theme.radius
                color: Theme.raised
                Txt {
                    id: words
                    x: Theme.pad
                    y: Theme.space2
                    width: bubble.width - 2 * Theme.pad
                    text: root.item.text + (root.item.pictures > 0 ? "\n" + (root.item.pictures === 1 ? qsTr("1 picture") : qsTr("%n pictures", "", root.item.pictures)) : "")
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    elide: Text.ElideNone
                    Accessible.name: qsTr("You: %1").arg(text)
                }
            }
        }
    }
    Component {
        id: answer
        Column {
            spacing: Theme.space2
            Repeater {
                model: root.item.blocks
                Loader {
                    id: part
                    required property var modelData
                    width: root.width
                    sourceComponent: modelData.kind === "code" ? code : words
                    Component {
                        id: code
                        ChatCode { text: part.modelData.text }
                    }
                    Component {
                        id: words
                        Item {
                            implicitHeight: text.implicitHeight
                            Txt {
                                id: marker
                                visible: part.modelData.kind === "item"
                                x: visible ? Theme.space3 * (part.modelData.depth || 0) : 0
                                text: part.modelData.mark || ""
                                muted: true
                                Accessible.ignored: true
                            }
                            // The markup is made by the app from the model's words: bold, italics, code
                            // and links, never a picture (docs/wiki/agent-security.md).
                            Txt {
                                id: text
                                x: marker.visible ? marker.x + Math.max(marker.width, Theme.space3) + Theme.space1 : 0
                                width: parent.width - x
                                text: part.modelData.text
                                textFormat: Text.StyledText
                                linkColor: Theme.accent
                                font.weight: part.modelData.kind === "heading" ? Font.DemiBold : Font.Normal
                                wrapMode: Text.Wrap
                                elide: Text.ElideNone
                                onLinkActivated: link => root.linkRequested(link)
                            }
                        }
                    }
                }
            }
        }
    }
    Component {
        id: thought
        Txt {
            text: root.item.text
            textFormat: Text.PlainText
            muted: true
            small: true
            wrapMode: Text.Wrap
            maximumLineCount: 3
        }
    }
    Component {
        id: step
        ChatStep {
            item: root.item
            onDetailsRequested: {
                var got = root.run("details", { index: root.item.index })
                details = got.ok ? got.result : null
            }
            onFileRequested: what => {
                var got = root.run("exported_file", { index: root.item.index })
                if (got.ok)
                    root.fileOpened(got.result[what])
            }
        }
    }
    Component {
        id: plan
        Rectangle {
            implicitHeight: list.implicitHeight + 2 * Theme.space2
            radius: Theme.radius
            color: Theme.raised
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Plan")
            Column {
                id: list
                x: Theme.pad
                y: Theme.space2
                width: parent.width - 2 * Theme.pad
                spacing: Theme.space1
                Repeater {
                    model: root.item.steps
                    Row {
                        required property var modelData
                        readonly property bool past: modelData.state === "done" || modelData.state === "dropped"
                        spacing: Theme.space2
                        Icon {
                            y: Theme.borderWidth
                            size: Theme.iconSizeSmall
                            name: modelData.state === "done" ? "check" : (modelData.state === "doing" ? "circle-dot" : (modelData.state === "dropped" ? "x" : "circle"))
                            color: modelData.state === "doing" ? Theme.text : Theme.muted
                        }
                        Txt {
                            width: list.width - Theme.iconSizeSmall - Theme.space2
                            text: modelData.text
                            textFormat: Text.PlainText
                            muted: past
                            wrapMode: Text.Wrap
                            elide: Text.ElideNone
                            Accessible.name: text + ", " + modelData.state
                        }
                    }
                }
            }
        }
    }
    Component {
        id: helper
        ChatHelper {
            item: root.item
            waits: root.drafts.indexOf(root.item.draft) >= 0
            looking: root.looking !== null && root.looking === root.item.draft
            working: root.working
            run: root.run
            onReadRequested: root.helperRequested(root.item.name)
        }
    }
    Component {
        id: proposal
        ChatNote {
            item: root.item
            onDecided: keep => root.run("keep_note", { index: root.item.index, keep: keep })
        }
    }
    Component {
        id: ask
        ChatCard {
            item: root.item
            comparable: {
                var mine = root.item.question.versions || []
                return root.offer !== null && root.offer.versions.some(function (version) { return mine.indexOf(version.draft) >= 0 })
            }
            onCompareRequested: root.versionsRequested(root.item.answer === null ? root.item.ask : -1)
            onDecided: (decision, without) => root.run("answer", { ask: root.item.ask, decision: decision, without: without })
            onReplied: text => root.run("answer", { ask: root.item.ask, text: text })
        }
    }
    Component {
        id: end
        Column {
            spacing: Theme.space1
            Txt {
                visible: root.item.outcome !== "finished"
                width: root.width
                text: ChatText.outcome(root.item.outcome)
                color: root.item.outcome.failed !== undefined ? Theme.danger : Theme.muted
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Txt {
                readonly property string told: ChatText.facts(root.item.facts)
                visible: told !== ""
                width: root.width
                text: told
                textFormat: Text.PlainText
                muted: true
                small: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Flow {
                visible: root.item.turn !== ""
                width: root.width
                spacing: Theme.space1
                Btn {
                    text: qsTr("Undo")
                    icon: "undo-2"
                    variant: "ghost"
                    name: qsTr("Undo everything from this turn")
                    enabled: !root.working
                    onActivated: root.run("undo_turn", { turn: root.item.turn })
                }
                IconBtn {
                    icon: "eye"
                    name: qsTr("Compare with before")
                    checkable: true
                    follows: root.comparing === root.item.turn
                    onToggled: on => root.run("compare", on ? { turn: root.item.turn } : ({}))
                }
                IconBtn {
                    icon: "scan-line"
                    name: qsTr("Show what changed on the timeline")
                    onActivated: root.changesRequested(root.item.turn)
                }
                IconBtn {
                    icon: "list-checks"
                    name: qsTr("Check the edit for mistakes")
                    onActivated: root.checkRequested()
                }
                IconBtn {
                    icon: "users"
                    name: qsTr("Have the video reviewed with fresh eyes")
                    enabled: !root.working
                    onActivated: root.run("send", { text: qsTr("Have the video reviewed with fresh eyes, then improve what convinces you."), without: [] })
                }
            }
        }
    }
    Component {
        id: note
        Txt {
            text: root.item.note === "shortened" ? qsTr("Earlier messages were summed up for the model") : qsTr("The app was closed while the agent worked")
            muted: true
            small: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
}
