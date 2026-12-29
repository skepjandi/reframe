import QtQuick
import QtQuick.Controls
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
    // `within`: where to look, the editor if not given.
    function press(name, within) {
        var place = within || shell
        until(function () { return control(place, name) !== null }, "a control called " + name)
        var found = control(place, name)
        found.forceActiveFocus()
        drv.key(0, Qt.Key_Space, 0, " ")
        drv.key(1, Qt.Key_Space, 0, " ")
        drv.settle()
    }
    // The text field with this accessible name.
    function named(item, name) {
        if (item.visible && item.Accessible.name === name && item.text !== undefined)
            return item
        for (var i = 0; i < item.children.length; i++) {
            var found = named(item.children[i], name)
            if (found)
                return found
        }
        return null
    }
    function field(item) { return named(item, "Message to the agent") }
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

    function close() {
        drv.key(0, Qt.Key_Escape, 0, "")
        drv.key(1, Qt.Key_Escape, 0, "")
        drv.wait(300)
    }

    // A ChatGPT plan is signed in to and takes no key. The sign-in itself would open a browser.
    function plan() {
        win.agent("choose_service", { service: "chat_gpt" })
        drv.wait(100)
        check(win.agentStatus.ready === "no_key", "a plan without a sign-in is " + win.agentStatus.ready)
        press("Sign in")
        drv.wait(300)
        var shown = names()
        check(shown.indexOf("Continue with ChatGPT") >= 0, "there is no sign-in: " + shown)
        check(shown.indexOf("Key") < 0, "a plan asks for a key: " + shown)
        close()
    }

    // What needs a model asks first; "Not now" downloads nothing.
    function onDeviceModels(clip) {
        check(!win.act("set_cutout", { clip: clip, on: true }).ok, "a cutout works without its model")
        drv.wait(300)
        var shown = names()
        check(shown.indexOf("Download") >= 0 && shown.indexOf("Not now") >= 0, "nothing asks for the download: " + shown)
        drv.key(0, Qt.Key_Escape, 0, "")
        drv.key(1, Qt.Key_Escape, 0, "")
        drv.wait(300)
        check(names().indexOf("Not now") < 0, "the question stays open")
        check(win.onDeviceModels.models.every(function (m) { return m.state === "missing" }), "something is downloaded without a yes")
        shell.modelSettingsRequested()
        drv.wait(300)
        shown = names()
        check(shown.indexOf("Download Whisper tiny") >= 0 && shown.indexOf("Licence of Whisper tiny") >= 0, "the models are not listed: " + shown)
        drv.key(0, Qt.Key_Escape, 0, "")
        drv.key(1, Qt.Key_Escape, 0, "")
        drv.wait(300)
    }

    // A picture from the user's own server: connect it, say what to make, and it is with the media.
    function generating() {
        var dialogs = shell.Overlay.overlay
        if (Theme.phone) {
            shell.pickPhoneTool("generate")
        } else {
            var tab = control(shell, "Generate")
            check(tab !== null, "there is no tab for Generate")
            var at = tab.mapToItem(null, tab.width / 2, tab.height / 2)
            drv.mouse(0, at.x, at.y, 1, 0)
            drv.mouse(1, at.x, at.y, 1, 0)
        }
        drv.wait(300)
        check(shell.tool === "generate", "the tool Generate cannot be reached")
        press("Choose how")
        drv.wait(300)
        var shown = names()
        // Not its download, which a computer with too little memory for it does not offer.
        check(shown.indexOf("Licence of FLUX.2 klein") >= 0 && shown.indexOf("Connect OpenRouter") >= 0, "the ways to generate are not listed: " + shown)
        press("Connect Your own server", dialogs)
        drv.settle()
        named(dialogs, "Address of the server").text = win.e2eArg("agent")
        press("Save Your own server", dialogs)
        check(win.making.makers.length === 1, "the server is not connected: " + JSON.stringify(win.making))
        drv.key(0, Qt.Key_Escape, 0, "")
        drv.key(1, Qt.Key_Escape, 0, "")
        drv.wait(300)
        check(control(shell, "Make it") === null, "nothing can be made of no words")
        var words = named(shell, "Description")
        words.forceActiveFocus()
        words.text = "A lake"
        press("Make it")
        until(function () { return win.making.jobs.length === 1 && win.making.jobs[0].state !== "running" }, "the end of the making")
        check(win.making.jobs[0].state === "done", "it was not made: " + JSON.stringify(win.making.jobs))
        until(function () { return win.assetData.assets.length === 2 }, "the picture with the media")
        press("Take A lake off this list")
        check(win.making.jobs.length === 0, "the finished one stays in the list")
        shell.toolPanel.close()
        shell.tool = "media"
        drv.wait(300)
    }

    // The check runs without a provider and says what it found.
    function checking() {
        shell.checkRequested()
        until(function () { return names().indexOf("Check again") >= 0 }, "the end of the check")
        var found = names().filter(function (name) { return /^(error|warning|note) at /.test(name) })
        check(found.length > 0, "a still picture is not found: " + names())
        drv.key(0, Qt.Key_Escape, 0, "")
        drv.key(1, Qt.Key_Escape, 0, "")
        drv.wait(300)
    }
    function keys(text) {
        for (var i = 0; i < text.length; i++) {
            drv.key(0, 0, 0, text[i])
            drv.key(1, 0, 0, text[i])
        }
        drv.key(0, Qt.Key_Return, 0, "\r")
        drv.key(1, Qt.Key_Return, 0, "\r")
        drv.wait(300)
    }
    // A box dragged on the picture, a point tapped on it, and Enter for all of it.
    function notes() {
        var stage = shell.player.stageRect
        function at(x, y) { return shell.player.mapToItem(null, stage.x + stage.width * x, stage.y + stage.height * y) }
        function begin() {
            win.act("seek", { time: "0" })
            shell.player.pinningToggled(true)
            drv.wait(50)
            check(win.pinning, "a note cannot be placed")
        }
        begin()
        var from = at(0.25, 0.25), to = at(0.75, 0.5)
        drv.mouse(0, from.x, from.y, 1, 0)
        for (var step = 1; step <= 8; step++)
            drv.mouse(2, from.x + (to.x - from.x) * step / 8, from.y + (to.y - from.y) * step / 8, 1, 0)
        drv.mouse(1, to.x, to.y, 1, 0)
        drv.wait(300)
        keys("Bigger")
        var pin = win.timelineData.pins[0]
        check(!!pin && pin.text === "Bigger", "the note was not saved: " + JSON.stringify(win.timelineData.pins))
        check(Math.abs(pin.area.x - 0.25) < 0.05 && Math.abs(pin.area.width - 0.5) < 0.05, "the box is elsewhere: " + JSON.stringify(pin.area))
        begin()
        drv.mouse(0, from.x, from.y, 1, 0)
        drv.mouse(1, from.x, from.y, 1, 0)
        drv.wait(300)
        keys("Here")
        begin()
        keys("")
        keys("All")
        var pins = win.timelineData.pins
        check(pins.length === 3 && pins[1].area.width === 0 && pins[2].area === null, "a point and all of it: " + JSON.stringify(pins))
        check(win.pinsNow.length === 3 && names().indexOf("Note 1: Bigger") >= 0, "the notes are not on the picture: " + names())
        check(!win.playheadData.playing && win.playheadData.playhead === 0, "pointing plays the video")

        shell.notesRequested()
        drv.wait(300)
        check(names().filter(function (name) { return name.indexOf("Mark as done") === 0 }).length === 3, "the notes are not listed: " + names())
        drv.key(0, Qt.Key_Escape, 0, "")
        drv.key(1, Qt.Key_Escape, 0, "")
        drv.wait(300)
        pins.forEach(function (pin) { win.act("remove_pin", { pin: pin.id }) })
        check(win.timelineData.pins.length === 0, "the notes stay")
    }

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
        var placed = win.e2eAction("add_to_timeline", { asset: win.assetData.assets[0].id }).created[0]
        drv.wait(100)
        onDeviceModels(placed)
        generating()
        checking()
        notes()

        // Without a provider the project is in Edit, and the chat says what is missing.
        check(!shell.chatting, "a project without a provider did not open in Edit")
        swap()
        check(shell.chatting, "the shortcut did not switch to the chat")
        check(names().indexOf("Set up AI") >= 0, "the chat does not offer to set up AI")
        check(shell.player.width > 60 && shell.player.height > 60, "the player is not visible beside the chat")

        plan()

        win.agent("choose_service", { service: "custom" })
        win.agent("set_address", { address: win.e2eArg("agent") })
        win.agent("set_key", { key: "test-key" })
        until(function () { return win.agentSettings.test.state === "ok" }, "the test of the connection")
        win.agent("choose_model", { model: "small" })
        check(win.agentStatus.ready === "no_consent", "the agent is ready without consent")
        win.agent("accept", {})
        drv.wait(100)

        type("/login")
        send()
        drv.wait(300)
        check(names().indexOf("Test connection") >= 0, "/login does not open the settings")
        check(store.draft === "" && rows().length === 0, "/login went to the model")
        close()

        type("/rough")
        until(function () { return control(shell, "/rough-cut") !== null }, "the offer of a skill")
        press("/rough-cut")
        check(store.draft === "/rough-cut ", "the skill was not completed: " + store.draft)
        field(shell).text = ""
        type("Cut @")
        check(names().some(function (name) { return /^@.+#[0-9]+$/.test(name) }), "nothing is offered to name: " + names())
        drv.key(0, Qt.Key_Tab, 0, "\t")
        drv.key(1, Qt.Key_Tab, 0, "\t")
        drv.settle()
        check(/^Cut @\S+#[0-9]+ $/.test(store.draft), "the clip was not named: " + store.draft)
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
        check(names().indexOf("Use cinetic-studio") >= 0, "the skills by others are not shown")
        // The button is only looked for: pressing it would go to the network.
        check(names().indexOf("Look for newer versions") >= 0 && names().indexOf("Look for newer versions once a day") >= 0, "newer skills cannot be looked for")
        check(win.agentSettings.skill_updates === false, "newer skills are loaded without being asked for")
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
