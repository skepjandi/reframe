pragma Singleton
import QtQuick

// The words for on-device models and for services that generate media, the same everywhere.
QtObject {
    readonly property var _purposes: ({
        "transcribe": qsTr("Writes down speech, for captions and for finding what was said."),
        "voice-activity": qsTr("Finds where somebody speaks. Writing down speech needs it."),
        "matte": qsTr("Cuts people out of their background."),
        "faces": qsTr("Finds faces and whether their eyes are open, for suggested thumbnails. It does not know who somebody is."),
        "speak": qsTr("Speaks English text, for voice-overs. Seven voices."),
        "paint": qsTr("Makes pictures from a description. It takes from half a minute to several minutes for each."),
        "choose": qsTr("Finds the thing in a photo that you press on."),
        "read": qsTr("Reads the text in a picture, to turn a flat poster into layers.")
    })
    function purpose(model) {
        return (_purposes[model.feature] || "")
                + (model.id === "whisper-base-q5_1" ? " " + qsTr("Makes fewer mistakes than Whisper tiny and takes longer.") : "")
    }
    // What a service does with the words it gets, as its own pages say.
    readonly property var _keeps: ({
        "gemini": qsTr("It is asked to store nothing. With a free account Google may use the words and pictures to improve its products."),
        "open_router": qsTr("It passes the words on to the company that runs the model, whose rules apply too."),
        "open_ai": qsTr("It keeps the words and pictures for up to 30 days to look for abuse and does not train with them."),
        "eleven_labs": qsTr("It may train with the words unless you switch that off in your account there. What a free account makes is not for commercial use."),
        "fal": qsTr("It is asked not to keep the words. For an hour, anybody who knows the address of the file can open it."),
        "media_server": qsTr("Any server that answers like OpenAI's for pictures or speech, on this device or in your network. The words go nowhere else.")
    })
    function keeps(service) { return _keeps[service] || "" }
    // Services have a name of their own, the user's server has not.
    function service(id, name) { return id === "media_server" ? qsTr("Your own server") : name }
    readonly property var _sounds: ({
        "warm": qsTr("warm"), "lively": qsTr("lively"), "whispering": qsTr("whispering"), "calm": qsTr("calm"),
        "firm": qsTr("firm"), "energetic": qsTr("energetic"), "upbeat": qsTr("upbeat"), "informative": qsTr("informative"),
        "breezy": qsTr("breezy"), "friendly": qsTr("friendly"), "mature": qsTr("mature"), "soft": qsTr("soft"),
        "even": qsTr("even"), "youthful": qsTr("youthful"), "deep": qsTr("deep"), "clear": qsTr("clear"),
        "steady": qsTr("steady"), "smooth": qsTr("smooth"), "husky": qsTr("husky"), "reassuring": qsTr("reassuring")
    })
    // A voice and how it sounds.
    function voice(voice) { return _sounds[voice.how] ? qsTr("%1, %2").arg(voice.name).arg(_sounds[voice.how]) : voice.name }
    function offer(offer) {
        return qsTr("%1, %2 from %3. It stays on this device and works without a connection afterwards. Nothing of yours is sent.")
                .arg(offer.names.join(", ")).arg(Format.megabytes(offer.bytes)).arg(offer.hosts.join(", "))
                + (Theme.phone ? " " + qsTr("It uses mobile data when you are not on Wi-Fi.") : "")
    }
}
