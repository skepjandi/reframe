#include "clipboard.h"

#include <QClipboard>
#include <QGuiApplication>
#include <QImage>

namespace reframe_ui {

void clipboard_put_text(rust::Str text)
{
    QGuiApplication::clipboard()->setText(QString::fromUtf8(text.data(), qsizetype(text.size())));
}

bool clipboard_put_picture(rust::Str file)
{
    const QImage picture(QString::fromUtf8(file.data(), qsizetype(file.size())));
    if (picture.isNull())
        return false;
    QGuiApplication::clipboard()->setImage(picture);
    return true;
}

rust::String clipboard_text()
{
    const QByteArray text = QGuiApplication::clipboard()->text().toUtf8();
    return rust::String(text.constData(), size_t(text.size()));
}

} // namespace reframe_ui
