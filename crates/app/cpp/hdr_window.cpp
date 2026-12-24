// Tells a window that asked for HDR (`_qt_sg_hdr_format`, see qml/HdrWindow.qml) whether it got it. Qt falls back
// to a normal picture on a screen without HDR and only writes that to a log.
#include <QEvent>
#include <QGuiApplication>
#include <QMetaObject>
#include <QQuickWindow>

// Without Qt's rendering headers (they are not in every package) the answer stays no.
#if __has_include(<rhi/qrhi.h>)
#include <rhi/qrhi.h>
#define REFRAME_KNOWS_SWAP_CHAIN 1
#endif

namespace {

#ifdef REFRAME_KNOWS_SWAP_CHAIN
class HdrWatcher : public QObject {
public:
    using QObject::QObject;

    bool eventFilter(QObject* object, QEvent* event) override {
        if (event->type() != QEvent::Show || object->property("_qt_sg_hdr_format").toString().isEmpty()) {
            return false;
        }
        auto* window = qobject_cast<QQuickWindow*>(object);
        if (window == nullptr || window->property("reframeWatched").toBool()) {
            return false;
        }
        window->setProperty("reframeWatched", true);
        // On the thread that draws, where the swap chain may be read.
        QObject::connect(
            window, &QQuickWindow::beforeFrameBegin, window,
            [window, known = -1]() mutable {
                const QRhiSwapChain* chain = window->swapChain();
                const int hdr = chain != nullptr && chain->format() != QRhiSwapChain::SDR ? 1 : 0;
                if (hdr != known) {
                    known = hdr;
                    QMetaObject::invokeMethod(
                        window, [window, hdr] { window->setProperty("showsHdr", hdr == 1); }, Qt::QueuedConnection);
                }
            },
            Qt::DirectConnection);
        return false;
    }
};
#endif

}  // namespace

extern "C" void reframe_watch_hdr_windows() {
#ifdef REFRAME_KNOWS_SWAP_CHAIN
    qGuiApp->installEventFilter(new HdrWatcher(qGuiApp));
#endif
}
