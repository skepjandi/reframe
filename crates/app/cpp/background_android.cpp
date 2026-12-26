// JNI side of the work that goes on without the app in front (crates/app/src/background.rs) and of what
// the phone reports about itself (crates/app/src/device.rs). The Java classes are WorkService and Device
// (android/package/src/surf/reframe/). Their `native` methods are registered explicitly, like the
// picker's (media_picker_android.cpp).
#include <QCoreApplication>
#include <QGuiApplication>
#include <QInputMethod>
#include <QJniEnvironment>
#include <QJniObject>
#include <QEvent>
#include <QString>
#include <QWindow>

#include <cstdint>

// Defined in Rust (crates/app/src/background.rs and device.rs).
extern "C" void reframe_background_stopped(bool bySystem);
extern "C" void reframe_device_strain(int32_t level);
extern "C" void reframe_device_memory_low();

namespace {

constexpr char Service[] = "surf/reframe/WorkService";
constexpr char Device[] = "surf/reframe/Device";
constexpr char Activity[] = "surf/reframe/ReframeActivity";

void nativeStopped(JNIEnv *, jclass, jboolean bySystem)
{
    reframe_background_stopped(bySystem == JNI_TRUE);
}

void nativeStrain(JNIEnv *, jclass, jint level)
{
    reframe_device_strain(level);
}

void nativeMemoryLow(JNIEnv *, jclass)
{
    reframe_device_memory_low();
}

bool registerNatives()
{
    static const bool registered = [] {
        const JNINativeMethod methods[] = {
            { "nativeStopped", "(Z)V", reinterpret_cast<void *>(nativeStopped) },
        };
        QJniEnvironment env;
        return env.registerNativeMethods(Service, methods, 1);
    }();
    return registered;
}

// Back on the first page leaves the app in the background, as Android's own apps do. A window that
// closes ends the process a moment later, and takes a window opened again in that moment with it.
class LeaveOnBack final : public QObject
{
public:
    using QObject::QObject;

protected:
    bool eventFilter(QObject *watched, QEvent *event) override
    {
        const auto *window = event->type() == QEvent::Close ? qobject_cast<QWindow *>(watched) : nullptr;
        if (!window || window->transientParent())
            return false;
        event->ignore();
        QJniObject::callStaticMethod<void>(Activity, "leave", "()V");
        return true;
    }
};

// Another text field may ask the keyboard anew, so this is said again each time.
void typeInPlace()
{
    QJniObject::callStaticMethod<void>(Activity, "typeInPlace", "()V");
}

} // namespace

extern "C" void reframe_background_show(const char *title, int32_t kinds, int32_t percent)
{
    const QJniObject context = QNativeInterface::QAndroidApplication::context();
    if (!registerNatives() || !context.isValid())
        return;
    const QJniObject text = QJniObject::fromString(QString::fromUtf8(title));
    QJniObject::callStaticMethod<void>(Service, "show", "(Landroid/content/Context;Ljava/lang/String;II)V",
                                       context.object(), text.object<jstring>(),
                                       static_cast<jint>(kinds), static_cast<jint>(percent));
}

extern "C" void reframe_background_tell(const char *words)
{
    const QJniObject context = QNativeInterface::QAndroidApplication::context();
    if (!context.isValid())
        return;
    const QJniObject text = QJniObject::fromString(QString::fromUtf8(words));
    QJniObject::callStaticMethod<void>(Service, "tell", "(Landroid/content/Context;Ljava/lang/String;)V",
                                       context.object(), text.object<jstring>());
}

extern "C" void reframe_background_end()
{
    const QJniObject context = QNativeInterface::QAndroidApplication::context();
    if (context.isValid())
        QJniObject::callStaticMethod<void>(Service, "end", "(Landroid/content/Context;)V", context.object());
}

extern "C" void reframe_device_watch()
{
    const QJniObject context = QNativeInterface::QAndroidApplication::context();
    if (!context.isValid())
        return;
    const JNINativeMethod methods[] = {
        { "nativeStrain", "(I)V", reinterpret_cast<void *>(nativeStrain) },
        { "nativeMemoryLow", "()V", reinterpret_cast<void *>(nativeMemoryLow) },
    };
    QJniEnvironment env;
    if (env.registerNativeMethods(Device, methods, 2))
        QJniObject::callStaticMethod<void>(Device, "watch", "(Landroid/content/Context;)V", context.object());
    qGuiApp->installEventFilter(new LeaveOnBack(qGuiApp));
    QObject::connect(qGuiApp, &QGuiApplication::focusObjectChanged, qGuiApp, typeInPlace);
    QObject::connect(QGuiApplication::inputMethod(), &QInputMethod::visibleChanged, qGuiApp, typeInPlace);
}
