#include "frame_provider.h"

#include <QByteArray>
#include <QGuiApplication>
#include <QIcon>
#include <QImage>
#include <QLibraryInfo>
#include <QQmlApplicationEngine>
#include <QQuickImageProvider>
#include <QSize>
#include <QString>
#include <QVersionNumber>

#include <cstring>
#include <utility>

namespace {

// QML asks for "image://<provider>/<id>" and hands us only <id>; Rust wants the whole path, so
// each provider remembers its own name.
class ReframeImageProvider : public QQuickImageProvider {
public:
    explicit ReframeImageProvider(QString prefix)
        : QQuickImageProvider(QQuickImageProvider::Image), m_prefix(std::move(prefix)) {}

    QImage requestImage(const QString& id, QSize* size, const QSize& requestedSize) override {
        Q_UNUSED(requestedSize);
        const QByteArray key = (m_prefix + QLatin1Char('/') + id).toUtf8();
        uint32_t width = 0;
        uint32_t height = 0;
        uint8_t* data = nullptr;
        size_t len = 0;
        if (reframe_provider_image(key.constData(), static_cast<size_t>(key.size()), &width,
                                   &height, &data, &len) != 0) {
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
        if (size != nullptr) {
            *size = image.size();
        }
        return image;
    }

private:
    QString m_prefix;
};

}  // namespace

extern "C" void reframe_register_image_providers(void* engine) {
    auto* e = static_cast<QQmlApplicationEngine*>(engine);
    // The engine takes ownership of the providers.
    e->addImageProvider(QStringLiteral("frames"), new ReframeImageProvider(QStringLiteral("frames")));
    e->addImageProvider(QStringLiteral("scopes"), new ReframeImageProvider(QStringLiteral("scopes")));
    e->addImageProvider(QStringLiteral("thumbs"), new ReframeImageProvider(QStringLiteral("thumbs")));
    e->addImageProvider(QStringLiteral("waveforms"), new ReframeImageProvider(QStringLiteral("waveforms")));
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

extern "C" int reframe_provider_request(const char* provider, const char* id, uint32_t* width,
                                         uint32_t* height, uint8_t* out, size_t capacity) {
    ReframeImageProvider p{QString::fromUtf8(provider)};
    QSize size;
    const QImage image = p.requestImage(QString::fromUtf8(id), &size, QSize());
    if (image.isNull()) {
        return 1;
    }
    const size_t row = static_cast<size_t>(image.width()) * 4;
    if (row * static_cast<size_t>(image.height()) > capacity) {
        return 2;
    }
    for (int y = 0; y < image.height(); ++y) {
        std::memcpy(out + static_cast<size_t>(y) * row, image.constScanLine(y), row);
    }
    *width = static_cast<uint32_t>(image.width());
    *height = static_cast<uint32_t>(image.height());
    return 0;
}
