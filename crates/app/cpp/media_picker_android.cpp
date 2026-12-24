// JNI side of the Android Import pickers (crates/app/src/media_picker.rs). The picking itself is
// ReframeActivity (android/package/src/surf/reframe/ReframeActivity.java): this file starts it and
// forwards its answer to Rust. Qt's loader dlopen()s the app library, so the Java `native` method
// is registered explicitly rather than found by name.
#include <QCoreApplication>
#include <QJniEnvironment>
#include <QJniObject>
#include <QString>

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

// Defined in Rust (crates/app/src/media_picker.rs).
extern "C" void reframe_media_picked(const char *const *paths, size_t count, int32_t failed);
extern "C" void reframe_media_shared(int32_t count);

namespace {

void nativePicked(JNIEnv *env, jclass, jobjectArray paths, jint failed)
{
    // QJniObject::toString reads the UTF-16 string; GetStringUTFChars would give modified UTF-8,
    // which differs for characters outside the BMP.
    std::vector<std::string> storage;
    const jsize count = paths ? env->GetArrayLength(paths) : 0;
    storage.reserve(static_cast<size_t>(count));
    for (jsize i = 0; i < count; ++i) {
        const QJniObject item = QJniObject::fromLocalRef(env->GetObjectArrayElement(paths, i));
        storage.push_back(item.toString().toStdString());
    }
    std::vector<const char *> pointers;
    pointers.reserve(storage.size());
    for (const std::string &path : storage)
        pointers.push_back(path.c_str());
    reframe_media_picked(pointers.data(), pointers.size(), failed);
}

void nativeShared(JNIEnv *, jclass, jint count)
{
    reframe_media_shared(count);
}

bool registerNatives()
{
    static const bool registered = [] {
        const JNINativeMethod methods[] = {
            { "nativePicked", "([Ljava/lang/String;I)V", reinterpret_cast<void *>(nativePicked) },
            { "nativeShared", "(I)V", reinterpret_cast<void *>(nativeShared) },
        };
        QJniEnvironment env;
        return env.registerNativeMethods("surf/reframe/ReframeActivity", methods, 2);
    }();
    return registered;
}

} // namespace

// The Java machine and the application's context, for the key store. The reference lives as long as the
// process.
extern "C" bool reframe_android_context(void **machine, void **context)
{
    const QJniObject activity = QNativeInterface::QAndroidApplication::context();
    if (!activity.isValid())
        return false;
    const QJniObject application = activity.callObjectMethod("getApplicationContext", "()Landroid/content/Context;");
    if (!application.isValid())
        return false;
    QJniEnvironment env;
    *machine = QJniEnvironment::javaVM();
    *context = env->NewGlobalRef(application.object());
    return *machine != nullptr && *context != nullptr;
}

// Tells about what was shared before the editor was there, and from now on at once.
extern "C" void reframe_share_watch()
{
    const QJniObject activity = QNativeInterface::QAndroidApplication::context();
    if (registerNatives() && activity.isValid())
        activity.callMethod<void>("tellShared");
}

// kind 0 is the gallery, 1 is files, 2 is what another app shared. The answer arrives through `reframe_media_picked`.
extern "C" bool reframe_pick_media(int32_t kind)
{
    if (!registerNatives())
        return false;
    const QJniObject activity = QNativeInterface::QAndroidApplication::context();
    if (!activity.isValid())
        return false;
    activity.callMethod<void>("pickMedia", "(I)V", static_cast<jint>(kind));
    return true;
}
