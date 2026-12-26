// Takes the caption off the window, whose place the app's own top bar takes (qml/WindowChrome.qml). The rest of
// the frame stays the system's: shadow, round corners, resizing, snapping and the window animations. Qt measures
// the frame after WM_NCCALCSIZE, so it knows about the change.
#include <QAbstractNativeEventFilter>
#include <QEvent>
#include <QGuiApplication>
#include <QPlatformSurfaceEvent>
#include <QPointer>
#include <QRectF>
#include <QWindow>

#include <windows.h>
#include <windowsx.h>
#include <shellapi.h>

namespace {

// A window asks for this by having the property: where its maximize button is.
constexpr char kMaximizeRect[] = "maximizeRect";
constexpr char kMaximizeHovered[] = "maximizeHovered";

int resizeBorder(HWND window) {
    const UINT dpi = GetDpiForWindow(window);
    return GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
}

// Without a taskbar in the way a maximized window covers the whole screen. Then Qt takes it for a full screen
// one, and a taskbar that hides itself does not come back over it. One pixel less, where that taskbar is.
void leaveEdge(RECT& client) {
    MONITORINFO monitor{};
    monitor.cbSize = sizeof(monitor);
    if (!GetMonitorInfoW(MonitorFromRect(&client, MONITOR_DEFAULTTONEAREST), &monitor)
        || !EqualRect(&client, &monitor.rcMonitor)) {
        return;
    }
    const auto hidesAt = [&monitor](UINT edge) {
        APPBARDATA bar{};
        bar.cbSize = sizeof(bar);
        bar.uEdge = edge;
        bar.rc = monitor.rcMonitor;
        return SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &bar) != 0;
    };
    if (hidesAt(ABE_TOP)) {
        client.top += 1;
    } else if (hidesAt(ABE_LEFT)) {
        client.left += 1;
    } else if (hidesAt(ABE_RIGHT)) {
        client.right -= 1;
    } else {
        client.bottom -= 1;
    }
}

class WindowChrome : public QObject, public QAbstractNativeEventFilter {
public:
    using QObject::QObject;

    bool eventFilter(QObject* object, QEvent* event) override {
        if (event->type() != QEvent::PlatformSurface || !object->property(kMaximizeRect).isValid()) {
            return false;
        }
        auto* window = qobject_cast<QWindow*>(object);
        if (window == nullptr) {
            return false;
        }
        if (static_cast<QPlatformSurfaceEvent*>(event)->surfaceEventType() != QPlatformSurfaceEvent::SurfaceCreated) {
            m_handle = nullptr;
            return false;
        }
        const QSize size = window->size();
        m_window = window;
        m_handle = reinterpret_cast<HWND>(window->winId());
        SetWindowPos(m_handle, nullptr, 0, 0, 0, 0,
                     SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        window->resize(size);
        return false;
    }

    bool nativeEventFilter(const QByteArray&, void* message, qintptr* result) override {
        const MSG& msg = *static_cast<MSG*>(message);
        // in full screen there is no frame
        if (m_handle == nullptr || msg.hwnd != m_handle || !m_window
            || (GetWindowLongPtrW(m_handle, GWL_STYLE) & WS_THICKFRAME) == 0) {
            return false;
        }
        switch (msg.message) {
        case WM_NCCALCSIZE:
            return msg.wParam != 0 && calculateClient(msg, result);
        case WM_NCHITTEST:
            *result = hitTest(msg);
            return true;
        case WM_NCMOUSEMOVE:
            setMaximizeHovered(msg.wParam == HTMAXBUTTON);
            return false;
        case WM_NCMOUSELEAVE:
        case WM_MOUSEMOVE:
            setMaximizeHovered(false);
            return false;
        // These come from the queue, where Qt has no `result` to write to.
        case WM_NCLBUTTONDOWN:
        case WM_NCLBUTTONDBLCLK:
            // the system would draw its own button
            return msg.wParam == HTMAXBUTTON;
        case WM_NCLBUTTONUP:
            if (msg.wParam != HTMAXBUTTON) {
                return false;
            }
            PostMessageW(m_handle, WM_SYSCOMMAND, IsZoomed(m_handle) ? SC_RESTORE : SC_MAXIMIZE, 0);
            return true;
        default:
            return false;
        }
    }

private:
    bool calculateClient(const MSG& msg, qintptr* result) const {
        RECT& client = reinterpret_cast<NCCALCSIZE_PARAMS*>(msg.lParam)->rgrc[0];
        const LONG top = client.top;
        *result = DefWindowProcW(m_handle, WM_NCCALCSIZE, msg.wParam, msg.lParam);
        if (*result != 0) {
            return true;
        }
        client.top = top;
        if (IsZoomed(m_handle)) {
            // a maximized window reaches over the screen by its border
            client.top += resizeBorder(m_handle);
            leaveEdge(client);
        }
        return true;
    }

    LRESULT hitTest(const MSG& msg) const {
        const LRESULT hit = DefWindowProcW(m_handle, WM_NCHITTEST, msg.wParam, msg.lParam);
        if (hit != HTCLIENT) {
            return hit;
        }
        POINT point{GET_X_LPARAM(msg.lParam), GET_Y_LPARAM(msg.lParam)};
        ScreenToClient(m_handle, &point);
        const int border = resizeBorder(m_handle);
        if (point.y < border && !IsZoomed(m_handle)) {
            RECT client{};
            GetClientRect(m_handle, &client);
            return point.x < border ? HTTOPLEFT : point.x >= client.right - border ? HTTOPRIGHT : HTTOP;
        }
        const qreal scale = m_window->devicePixelRatio();
        const QRectF button = m_window->property(kMaximizeRect).toRectF();
        return button.contains(point.x / scale, point.y / scale) ? HTMAXBUTTON : HTCLIENT;
    }

    void setMaximizeHovered(bool hovered) {
        if (hovered == m_hovered) {
            return;
        }
        m_hovered = hovered;
        m_window->setProperty(kMaximizeHovered, hovered);
        if (hovered) {
            TRACKMOUSEEVENT track{sizeof(track), TME_LEAVE | TME_NONCLIENT, m_handle, 0};
            TrackMouseEvent(&track);
        }
    }

    QPointer<QWindow> m_window;
    HWND m_handle = nullptr;
    bool m_hovered = false;
};

}  // namespace

extern "C" void reframe_adopt_window_chrome() {
    if (QGuiApplication::platformName() == QLatin1String("windows")) {
        auto* chrome = new WindowChrome(qGuiApp);
        qGuiApp->installEventFilter(chrome);
        qGuiApp->installNativeEventFilter(chrome);
    }
}
