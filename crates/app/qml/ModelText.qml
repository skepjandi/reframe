pragma Singleton
import QtQuick

// The words for on-device models, the same in the settings, the question and the chat.
QtObject {
    readonly property var _purposes: ({
        "transcribe": qsTr("Writes down speech, for captions and for finding what was said."),
        "voice-activity": qsTr("Finds where somebody speaks. Writing down speech needs it."),
        "matte": qsTr("Cuts people out of their background."),
        "faces": qsTr("Finds faces and whether their eyes are open, for suggested thumbnails. It does not know who somebody is.")
    })
    function purpose(model) {
        return (_purposes[model.feature] || "")
                + (model.id === "whisper-base-q5_1" ? " " + qsTr("Makes fewer mistakes than Whisper tiny and takes longer.") : "")
    }
    function offer(offer) {
        return qsTr("%1, %2 from %3. It stays on this device and works without a connection afterwards. Nothing of yours is sent.")
                .arg(offer.names.join(", ")).arg(Format.megabytes(offer.bytes)).arg(offer.hosts.join(", "))
                + (Theme.phone ? " " + qsTr("It uses mobile data when you are not on Wi-Fi.") : "")
    }
}
