// JNI side of crates/app/src/share.rs. The work is done by android/package/src/surf/reframe/Exports.java.
#include <QCoreApplication>
#include <QJniEnvironment>
#include <QJniObject>
#include <QString>

#include <cstddef>
#include <cstdint>

// Defined in Rust (crates/app/src/share.rs).
extern "C" void reframe_files_kept(const char *place, int32_t failed);

namespace {

constexpr auto kClass = "surf/reframe/Exports";

void nativeKept(JNIEnv *, jclass, jstring place, jint failed)
{
    reframe_files_kept(QJniObject(place).toString().toUtf8().constData(), failed);
}

// Qt's loader dlopen()s the app library, so the Java `native` method is registered and not found by name.
bool registerNatives()
{
    static const bool registered = [] {
        const JNINativeMethod methods[] = {
            { "nativeKept", "(Ljava/lang/String;I)V", reinterpret_cast<void *>(nativeKept) },
        };
        QJniEnvironment env;
        return env.registerNativeMethods(kClass, methods, 1);
    }();
    return registered;
}

bool call(const char *method, const char *const *paths, size_t count)
{
    const QJniObject activity = QNativeInterface::QAndroidApplication::context();
    QJniEnvironment env;
    if (!registerNatives() || !activity.isValid())
        return false;
    const jclass strings = env.findClass("java/lang/String");
    jobjectArray list = env->NewObjectArray(static_cast<jsize>(count), strings, nullptr);
    if (!list)
        return false;
    for (size_t i = 0; i < count; ++i)
        env->SetObjectArrayElement(list, static_cast<jsize>(i), QJniObject::fromString(QString::fromUtf8(paths[i])).object());
    QJniObject::callStaticMethod<void>(kClass, method, "(Landroid/content/Context;[Ljava/lang/String;)V",
                                       activity.object(), list);
    env->DeleteLocalRef(list);
    return !env.checkAndClearExceptions();
}

} // namespace

extern "C" bool reframe_share_files(const char *const *paths, size_t count)
{
    return call("share", paths, count);
}

extern "C" bool reframe_keep_files(const char *const *paths, size_t count)
{
    return call("keep", paths, count);
}
