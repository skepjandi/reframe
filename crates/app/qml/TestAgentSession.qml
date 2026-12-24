import QtQuick
import org.reframe.app

// A scripted turn in the real window (`--selftest-agent`, crates/app/tests/selftest.rs): set up a
// provider, type, see the words arrive, approve, undo the turn, edit by hand and come back.
QtObject {
    id: root
    property var win
    property var shell
    property var store
    property UiDriver drv: UiDriver {}

    function fail(message) {
        drv.report("FAIL agent: " + message)
        throw new Error(message)
    }
    function check(ok, message) { if (!ok) fail(message) }
    function until(done, message) {
        for (var i = 0; i < 1000; i++) {
            if (done())
                return
            drv.wait(20)
        }
        fail("never happened: " + message + " " + JSON.stringify(rows()))
    }
    function rows() {
        var out = []
        for (var i = 0; i < store.rows.count; i++)
            out.push(JSON.parse(store.rows.get(i).entry))
        return out
    }
    function kinds() { return rows().map(function (row) { return row.kind }) }
    function ends() { return kinds().filter(function (kind) { return kind === "end" }).length }
    // The control with this accessible name that can be used now.
    function control(item, name) {
        if (!item.visible)
            return null
        if (item.name === name && item.activate !== undefined && item.enabled)
            return item
        for (var i = 0; i < item.children.length; i++) {
            var found = control(item.children[i], name)
            if (found)
                return found
        }
        return null
    }
    function press(name) {
        until(function () { return control(shell, name) !== null }, "a control called " + name)
        var found = control(shell, name)
        found.forceActiveFocus()
        drv.key(0, Qt.Key_Space, 0, " ")
        drv.key(1, Qt.Key_Space, 0, " ")
        drv.settle()
    }
    function field(item) {
        if (item.visible && item.Accessible.name === "Message to the agent")
            return item
        for (var i = 0; i < item.children.length; i++) {
            var found = field(item.children[i])
            if (found)
                return found
        }
        return null
    }
    function type(text) {
        field(shell).forceActiveFocus()
        for (var i = 0; i < text.length; i++) {
            drv.key(0, 0, 0, text[i])
            drv.key(1, 0, 0, text[i])
        }
        drv.settle()
    }
    function send() {
        field(shell).forceActiveFocus()
        if (Theme.phone) {
            press("Send")
        } else {
            drv.key(0, Qt.Key_Return, 0, "\r")
            drv.key(1, Qt.Key_Return, 0, "\r")
        }
    }
    function swap() {
        shell.forceActiveFocus()
        drv.key(0, Qt.Key_J, Qt.ControlModifier, "j")
        drv.key(1, Qt.Key_J, Qt.ControlModifier, "j")
        drv.wait(250)
    }
    function names() { return JSON.parse(drv.a11yScan()).map(function (entry) { return entry.name }) }

    function run() {
        var width = Number(win.e2eArg("width"))
        if (width > 0) {
            win.width = width
            drv.settle()
        }
        win.e2eAction("new_project", { name: "Agent", width: 96, height: 64 })
        if (win.libraryFolder === "")
            win.e2eAction("save_project_as", { folder: win.e2eArg("project") })
        win.e2eAction("import_media", { paths: [win.e2eArg("media")] })
        until(function () { return win.assetData.assets.length > 0 && win.assetData.assets[0].has_video }, "the import")
        win.e2eAction("add_to_timeline", { asset: win.assetData.assets[0].id })
        drv.wait(100)

        // Without a provider the project is in Edit, and the chat says what is missing.
        check(!shell.chatting, "a project without a provider did not open in Edit")
        swap()
        check(shell.chatting, "the shortcut did not switch to the chat")
        check(names().indexOf("Set up AI") >= 0, "the chat does not offer to set up AI")
        check(shell.player.width > 60 && shell.player.height > 60, "the player is not visible beside the chat")

        win.agent("choose_service", { service: "custom" })
        win.agent("set_address", { address: win.e2eArg("agent") })
        win.agent("set_key", { key: "test-key" })
        until(function () { return win.agentSettings.test.state === "ok" }, "the test of the connection")
        win.agent("choose_model", { model: "small" })
        check(win.agentStatus.ready === "no_consent", "the agent is ready without consent")
        win.agent("accept", {})
        drv.wait(100)

        type("/rough")
        until(function () { return control(shell, "/rough-cut") !== null }, "the offer of a skill")
        press("/rough-cut")
        check(store.draft === "/rough-cut ", "the skill was not completed: " + store.draft)
        store.draft = ""
        field(shell).text = ""
        type("Mark it")
        check(store.draft === "Mark it", "the message was not typed: " + store.draft)
        // the draft outlives a look at the editor
        swap()
        swap()
        send()
        until(function () { return win.agentStatus.asking }, "the question before the export")
        check(win.timelineData.markers.length === 1, "the agent's edit is not there")
        press("Allow")
        until(function () { return ends() === 1 && !win.agentStatus.working }, "the end of the turn")
        var seen = kinds()
        check(seen[0] === "user" && seen.indexOf("step") > 0 && seen.indexOf("ask") > 0 && seen.indexOf("answer") > 0, "the chat shows " + seen)
        var answer = rows()[seen.indexOf("answer")].blocks[0].text
        check(answer.indexOf("one <b>marker</b> now") > 0, "the words did not arrive: " + answer)
        check(rows()[seen.indexOf("ask")].answer === "once", "the card does not show the answer")

        check(rows().some(function (row) { return row.exported === "exports/Cut.mp4" }), "the export has no card")
        check(control(shell, "Play the exported file") !== null, "the export cannot be played")
        check(String(win.fileUrl("/a b/c#d.mp4")) === "file:///a%20b/c%23d.mp4" && win.fileUrl("C:\\x\\y.mp4") === "file:///C:/x/y.mp4", "file addresses are wrong")
        var picker = control(shell, "Model")
        check(picker !== null && picker.model.length === 1 && picker.current === 0, "the model cannot be chosen in the chat")

        win.agent("new_skill", {})
        var skills = win.agentSettings.skills
        check(win.agent("save_skill", { text: skills.draft.text }).ok, "a new skill was not saved")
        check(win.agentSettings.skills.list.some(function (skill) { return skill.id === "mine/my-skill" }), "the new skill is not listed")
        press("Skills")
        drv.wait(300)
        check(names().indexOf("Use my-skill") >= 0 && names().indexOf("Read rough-cut") >= 0, "the skills are not shown")
        press("Undo everything from this turn")
        check(win.timelineData.markers.length === 0, "the turn was not undone")

        // A helper makes a version, and nothing of it is in the project before it is used.
        win.agent("choose_model", { model: "small", helper: true })
        check(win.agentSettings.helper.id === "small", "the model for helpers was not chosen")
        type("Make a version")
        send()
        until(function () { return ends() === 2 && !win.agentStatus.working }, "the end of the turn with a helper")
        var helpers = rows().filter(function (row) { return row.kind === "helper" })
        check(helpers.length === 1 && helpers[0].state === "done", "the helper is shown as " + JSON.stringify(helpers))
        check(win.timelineData.markers.length === 0, "the draft is in the project already")
        press("Show the draft of drafter-1")
        check(win.agentStatus.looking === helpers[0].draft, "the draft is not shown")
        press("Use the draft of drafter-1")
        check(win.timelineData.markers.length === 1, "the draft was not used")
        check(control(shell, "Use the draft of drafter-1") === null, "a used draft can be used again")
        press("What drafter-1 did")
        drv.wait(300)
        check(names().indexOf("Mark it, done") >= 0 && names().indexOf("Ask drafter-1") >= 0, "what the helper did is not shown")
        drv.key(0, Qt.Key_Escape, 0, "")
        drv.key(1, Qt.Key_Escape, 0, "")
        drv.wait(300)

        swap()
        check(!shell.chatting, "the shortcut did not switch back to Edit")
        var clip = win.allClips()[0]
        var before = clip.duration
        win.edit("trim_clip", { clip: String(clip.id), edge: "tail", delta: String(-Math.round(before / 4)), snap: false })
        check(win.allClips()[0].duration < before, "trimming by hand did not work")
        swap()
        check(ends() === 2, "the chat lost its messages")
        check(win.agentStatus.chips.some(function (chip) { return chip.kind === "changes" }), "the agent is not told what was changed by hand")
        check(names().indexOf("Message to the agent") >= 0, "the message field has no accessible name")
        drv.report("AGENT PASS " + LayoutClass.name)
    }
}
