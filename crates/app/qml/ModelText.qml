pragma Singleton
import QtQuick

// The words for on-device models, the same in the settings, the question and the chat.
QtObject {
    readonly property var _purposes: ({
        "transcribe": "Writes down speech, for captions and for finding what was said.",
        "voice-activity": "Finds where somebody speaks. Writing down speech needs it.",
        "matte": "Cuts people out of their background."
    })
    function purpose(model) {
        return (_purposes[model.feature] || "")
                + (model.id === "whisper-base-q5_1" ? " Makes fewer mistakes than Whisper tiny and takes longer." : "")
    }
    function offer(offer) {
        return offer.names.join(" and ") + ", " + Format.megabytes(offer.bytes) + " from " + offer.hosts.join(" and ")
                + ". It stays on this device and works without a connection afterwards. Nothing of yours is sent."
                + (Theme.phone ? " It uses mobile data when you are not on Wi-Fi." : "")
    }
}
