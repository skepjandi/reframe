#include "frame_provider.h"

#include <QByteArray>
#include <QGuiApplication>
#include <QIcon>
#include <QImage>
#include <QLibraryInfo>
#include <QQmlApplicationEngine>
#include <QQuickAsyncImageProvider>
#include <QQuickImageProvider>
#include <QRunnable>
#include <QSize>
#include <QString>
#include <QThread>
#include <QThreadPool>
#include <QVersionNumber>

#include <atomic>
#include <cstring>
#include <utility>

namespace {

// QML asks for "image://<provider>/<id>" and hands a provider only <id>; Rust wants both.
QByteArray pathOf(const QString& provider, const QString& id) {
    return (provider + QLatin1Char('/') + id).toUtf8();
}

// The picture that Rust has for a path, or a null one.
QImage pictureFor(const QByteArray& path) {
    uint32_t width = 0;
    uint32_t height = 0;
    uint8_t* data = nullptr;
    size_t len = 0;
    if (reframe_provider_image(path.constData(), static_cast<size_t>(path.size()), &width, &height,
                               &data, &len) != 0) {
        return QImage();
    }
    QImage image(static_cast<int>(width), static_cast<int>(height), QImage::Format_RGBA8888);
    if (image.isNull() || len < static_cast<size_t>(width) * height * 4) {
        reframe_provider_free(data, len);
        return QImage();
    }
    const size_t row = static_cast<size_t>(width) * 4;
    for (uint32_t y = 0; y < height; ++y) {
        std::memcpy(image.scanLine(static_cast<int>(y)), data + y * row, row);
    }
    reframe_provider_free(data, len);
    return image;
}

// For pictures that are there when they are asked for. Qt loads the asynchronous ones of a whole engine
// one after the other on one thread, so nothing that takes long may be asked of this provider.
class ReadyPictures : public QQuickImageProvider {
public:
    explicit ReadyPictures(QString name)
        : QQuickImageProvider(QQuickImageProvider::Image), m_name(std::move(name)) {}

    QImage requestImage(const QString& id, QSize* size, const QSize& requestedSize) override {
        Q_UNUSED(requestedSize);
        const QImage image = pictureFor(pathOf(m_name, id));
        if (size != nullptr) {
            *size = image.size();
        }
        return image;
    }

private:
    QString m_name;
};

class PictureInTheMaking : public QQuickImageResponse, public QRunnable {
public:
    explicit PictureInTheMaking(QByteArray path) : m_path(std::move(path)) { setAutoDelete(false); }

    void run() override {
        if (!m_cancelled.load()) {
            m_image = pictureFor(m_path);
        }
        // Qt deletes this object once it hears of it, so it is told on its own thread, and last.
        QMetaObject::invokeMethod(this, &QQuickImageResponse::finished, Qt::QueuedConnection);
    }

    void cancel() override { m_cancelled.store(true); }

    QQuickTextureFactory* textureFactory() const override {
        return QQuickTextureFactory::textureFactoryForImage(m_image);
    }

    QString errorString() const override {
        return m_image.isNull()
                   ? QStringLiteral("Failed to get image from provider: image://") + QString::fromUtf8(m_path)
                   : QString();
    }

private:
    QByteArray m_path;
    QImage m_image;
    std::atomic<bool> m_cancelled{false};
};

// For pictures that are made when they are asked for, which takes seconds for the thumbnails of a long
// video. They have a thread of their own, or the player would be black until they are done.
class SlowPictures : public QQuickAsyncImageProvider {
public:
    // The pool belongs to the application, which waits for it at the end: a picture that is being made
    // when the engine goes keeps its provider alive.
    explicit SlowPictures(QString name)
        : m_name(std::move(name)), m_pool(new QThreadPool(QCoreApplication::instance())) {
        // As on Qt's thread: one at a time, and everything else first.
        m_pool->setMaxThreadCount(1);
        m_pool->setThreadPriority(QThread::LowestPriority);
    }

    QQuickImageResponse* requestImageResponse(const QString& id, const QSize& requestedSize) override {
        Q_UNUSED(requestedSize);
        auto* picture = new PictureInTheMaking(pathOf(m_name, id));
        // Also as there, the newest first: it is the one that somebody looks at now.
        m_pool->start(picture, m_asked++);
        return picture;
    }

private:
    QString m_name;
    QThreadPool* m_pool;
    int m_asked = 0;
};

}  // namespace

extern "C" void reframe_register_image_providers(void* engine) {
    auto* e = static_cast<QQmlApplicationEngine*>(engine);
    // The engine takes ownership of the providers.
    for (const auto& name : {QStringLiteral("frames"), QStringLiteral("scopes"), QStringLiteral("versions")}) {
        e->addImageProvider(name, new ReadyPictures(name));
    }
    for (const auto& name : {QStringLiteral("thumbs"), QStringLiteral("waveforms")}) {
        e->addImageProvider(name, new SlowPictures(name));
    }
}

// Before Qt 6.10.3 the garbage collector can loop for ever, and take all memory, when it runs while a
// natively compiled QML function holds a list or an object (qtdeclarative 3179d424b8, 8e5e37aa15).
// There the functions run from their bytecode, which is compiled ahead of time all the same.
extern "C" void reframe_choose_qml_code() {
    if (QLibraryInfo::version() < QVersionNumber(6, 10, 3) && !qEnvironmentVariableIsSet("QML_DISK_CACHE")) {
        qputenv("QML_DISK_CACHE", "aot-bytecode,qmlc");
    }
}

extern "C" void reframe_set_window_icon() {
    QGuiApplication::setWindowIcon(QIcon(QStringLiteral(":/qt/qml/org/reframe/app/assets/brand/icon-256.png")));
}
