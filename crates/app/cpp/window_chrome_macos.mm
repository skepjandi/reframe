// Puts the system's window buttons on the app's own top bar (qml/WindowChrome.qml). Qt makes the title bar
// transparent and lets the content reach under it; the rest is only in AppKit.
#include <QEvent>
#include <QGuiApplication>
#include <QPlatformSurfaceEvent>
#include <QSizeF>
#include <QTimer>
#include <QWindow>

#import <AppKit/AppKit.h>

namespace {

// A window asks for this by having the property.
constexpr char kButtons[] = "nativeButtons";

NSWindow* native(QWindow* window) { return reinterpret_cast<NSView*>(window->winId()).window; }

// An empty toolbar makes the title bar as high as our top bar, and AppKit centres its buttons in it at every
// size and on every version. In full screen it would stay on the screen as an empty strip.
void setToolbar(NSWindow* window, bool shown) {
    window.toolbar = shown ? [[[NSToolbar alloc] initWithIdentifier:@"titlebar"] autorelease] : nil;
}

void measure(QWindow* window) {
    NSWindow* frame = native(window);
    NSButton* close = [frame standardWindowButton:NSWindowCloseButton];
    NSButton* zoom = [frame standardWindowButton:NSWindowZoomButton];
    if (close == nil || zoom == nil) {
        return;
    }
    const NSRect first = [close convertRect:close.bounds toView:nil];
    const NSRect last = [zoom convertRect:zoom.bounds toView:nil];
    // As much room after them as before them, and a bar they are in the middle of. The safe area is no measure
    // for that: macOS 27 makes it higher than the title bar.
    window->setProperty(kButtons, QSizeF(NSMaxX(last) + NSMinX(first), 2 * (NSHeight(frame.frame) - NSMidY(first))));
}

class WindowChrome : public QObject {
public:
    using QObject::QObject;

    bool eventFilter(QObject* object, QEvent* event) override {
        const bool created = event->type() == QEvent::PlatformSurface
            && static_cast<QPlatformSurfaceEvent*>(event)->surfaceEventType() == QPlatformSurfaceEvent::SurfaceCreated;
        if ((!created && event->type() != QEvent::Show) || !object->property(kButtons).isValid()) {
            return false;
        }
        auto* window = qobject_cast<QWindow*>(object);
        if (window == nullptr) {
            return false;
        }
        if (created) {
            adopt(window);
        } else {
            // laid out once it is on the screen
            QTimer::singleShot(0, window, [window] { measure(window); });
        }
        return false;
    }

private:
    static void adopt(QWindow* window) {
        const QSize size = window->size();
        // Asked for from the start, Qt makes the window higher by a title bar.
        window->setFlags(window->flags() | Qt::ExpandedClientAreaHint | Qt::NoTitleBarBackgroundHint);
        NSWindow* frame = native(window);
        frame.titleVisibility = NSWindowTitleHidden;
        frame.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
        frame.toolbarStyle = NSWindowToolbarStyleUnified;
        setToolbar(frame, true);
        window->resize(size);
        NSNotificationCenter* center = NSNotificationCenter.defaultCenter;
        [center addObserverForName:NSWindowWillEnterFullScreenNotification object:frame queue:nil
                        usingBlock:^(NSNotification* note) { setToolbar(note.object, false); }];
        [center addObserverForName:NSWindowWillExitFullScreenNotification object:frame queue:nil
                        usingBlock:^(NSNotification* note) { setToolbar(note.object, true); }];
    }
};

}  // namespace

extern "C" void reframe_adopt_window_chrome() {
    if (QGuiApplication::platformName() == QLatin1String("cocoa")) {
        qGuiApp->installEventFilter(new WindowChrome(qGuiApp));
    }
}
