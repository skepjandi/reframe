#include "ui_driver.h"

#include <QAccessible>
#include <QCoreApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QQuickItem>
#include <QEventPoint>
#include <QGuiApplication>
#include <QImage>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QMutex>
#include <QPointingDevice>
#include <QQuickWindow>
#include <QTouchEvent>
#include <QWheelEvent>
#include <QtTest/qtestmouse.h>
#include <QtTest/qtestsystem.h>
#include <QtTest/qtesttouch.h>

#include <optional>

namespace reframe_ui {
namespace {

QMutex g_log_lock;
QStringList g_log;
QtMessageHandler g_previous = nullptr;

void capture(QtMsgType type, const QMessageLogContext &context, const QString &message) {
    if (type != QtDebugMsg && type != QtInfoMsg) {
        QMutexLocker lock(&g_log_lock);
        g_log << message;
    }
    if (g_previous) {
        g_previous(type, context, message);
    }
}

QQuickWindow *window() {
    for (QWindow *w : QGuiApplication::topLevelWindows()) {
        if (auto *quick = qobject_cast<QQuickWindow *>(w)) {
            if (quick->isVisible()) {
                return quick;
            }
        }
    }
    return nullptr;
}

} // namespace

void install_log_capture() {
    if (!g_previous) {
        g_previous = qInstallMessageHandler(capture);
    }
}

rust::String captured_log() {
    QMutexLocker lock(&g_log_lock);
    return rust::String(g_log.join('\n').toStdString());
}

void clear_log() {
    QMutexLocker lock(&g_log_lock);
    g_log.clear();
}

bool mouse(int32_t kind, double x, double y, int32_t button, int32_t mods) {
    QQuickWindow *win = window();
    if (!win) {
        return false;
    }
    // QtTest feeds the events through the same path as the platform plugin, so handlers see real
    // press positions, button state and timestamps (taps, drag thresholds).
    const auto btn = static_cast<Qt::MouseButton>(button);
    const auto modifiers = static_cast<Qt::KeyboardModifiers>(mods);
    const QPoint pos(qRound(x), qRound(y));
    switch (kind) {
    case 0:
        QTest::mousePress(win, btn, modifiers, pos);
        break;
    case 1:
        QTest::mouseRelease(win, btn, modifiers, pos);
        break;
    case 3:
        QTest::mouseDClick(win, btn, modifiers, pos);
        break;
    default:
        QTest::mouseEvent(QTest::MouseMove, win, Qt::NoButton, modifiers, pos);
        break;
    }
    return true;
}

bool wheel(double x, double y, double dx, double dy, int32_t mods) {
    QQuickWindow *win = window();
    if (!win) {
        return false;
    }
    const QPointF local(x, y);
    QWheelEvent event(local, win->mapToGlobal(local), QPoint(), QPoint(int(dx), int(dy)),
                      Qt::NoButton, static_cast<Qt::KeyboardModifiers>(mods), Qt::NoScrollPhase,
                      false);
    return QCoreApplication::sendEvent(win, &event);
}

bool key(int32_t kind, int32_t key, int32_t mods, rust::Str text) {
    QQuickWindow *win = window();
    if (!win) {
        return false;
    }
    QKeyEvent event(kind == 0 ? QEvent::KeyPress : QEvent::KeyRelease, key,
                    static_cast<Qt::KeyboardModifiers>(mods),
                    QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size())));
    return QCoreApplication::sendEvent(win, &event);
}

bool touch(int32_t kind, int32_t id, double x, double y) {
    QQuickWindow *win = window();
    if (!win) {
        return false;
    }
    // QtTest registers the points with the device the way a real touch screen does.
    static QPointingDevice *device = QTest::createTouchDevice();
    const QPoint point(qRound(x), qRound(y));
    // One sequence spans a gesture: QTest keeps the earlier points of the sequence as stationary
    // ones, so a drag arrives as press, moves, release exactly like a finger on glass.
    static std::optional<QTest::QTouchEventSequence> sequence;
    static int down = 0;
    if (!sequence) {
        sequence.emplace(QTest::touchEvent(win, device, false));
    }
    if (kind == 0) {
        sequence->press(id, point, win);
        ++down;
    } else if (kind == 1) {
        sequence->move(id, point, win);
    } else {
        sequence->release(id, point, win);
        --down;
    }
    const bool delivered = sequence->commit(true);
    if (down <= 0) {
        down = 0;
        sequence.reset();
    }
    return delivered;
}

uint32_t pixel(int32_t x, int32_t y) {
    QQuickWindow *win = window();
    if (!win) {
        return 0;
    }
    const QImage image = win->grabWindow();
    return image.pixel(x, y);
}

void settle() {
    // destroy() on a QML object is a deferred delete: it must run before the next gesture, or the
    // stale item keeps catching input at its old position.
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    QCoreApplication::processEvents(QEventLoop::AllEvents, 50);
    if (QQuickWindow *win = window()) {
        win->grabWindow();
    }
    QCoreApplication::processEvents(QEventLoop::AllEvents, 50);
}

void wait_ms(int32_t ms) {
    QTest::qWait(ms);
    settle();
}

namespace {

QString accessible_name(QObject *object) {
    QAccessible::setActive(true);
    if (QAccessibleInterface *iface = QAccessible::queryAccessibleInterface(object)) {
        return iface->text(QAccessible::Name);
    }
    return QString();
}

void scan(QQuickItem *item, QJsonArray &out) {
    if (item->isVisible() && item->activeFocusOnTab()) {
        QJsonObject entry;
        entry["name"] = accessible_name(item);
        entry["class"] = QString::fromUtf8(item->metaObject()->className());
        entry["width"] = item->width();
        entry["height"] = item->height();
        entry["enabled"] = item->isEnabled();
        out.append(entry);
    }
    for (QQuickItem *child : item->childItems()) {
        scan(child, out);
    }
}

} // namespace

rust::String a11y_scan() {
    QJsonArray out;
    if (QQuickWindow *win = window()) {
        scan(win->contentItem(), out);
    }
    return rust::String(QJsonDocument(out).toJson(QJsonDocument::Compact).toStdString());
}

rust::String focus_name() {
    QQuickWindow *win = window();
    if (!win || !win->activeFocusItem()) {
        return rust::String();
    }
    for (QQuickItem *item = win->activeFocusItem(); item; item = item->parentItem()) {
        const QString name = accessible_name(item);
        if (!name.isEmpty()) {
            return rust::String(name.toStdString());
        }
    }
    return rust::String();
}

} // namespace reframe_ui
