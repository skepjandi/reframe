#include "language.h"

#include <QDir>
#include <QGuiApplication>
#include <QLocale>
#include <QPointer>
#include <QQmlEngine>
#include <QStandardPaths>
#include <QTranslator>

namespace {

constexpr auto kFolder = ":/qt/qml/org/reframe/app/i18n/";
// The context of what comes from Rust, in every catalogue.
constexpr auto kFromRust = "Rust";

QPointer<QQmlEngine> g_engine;
QTranslator *g_translator = nullptr;

// Makes every text 40% longer, with marks at its ends and accents. Placeholders stay.
class TestLanguage : public QTranslator {
public:
    using QTranslator::QTranslator;
    bool isEmpty() const override { return false; }
    QString translate(const char *, const char *source, const char *, int) const override
    {
        static const QString plain = QStringLiteral("aceinouyACEINOUY");
        static const QString marked = QStringLiteral("áçéíñóúýÁÇÉÍÑÓÚÝ");
        const QString text = QString::fromUtf8(source);
        QString out = QStringLiteral("[");
        for (qsizetype at = 0; at < text.size(); ++at) {
            if (text[at] == u'%' && at + 1 < text.size()) {
                out += text[at];
                out += text[++at];
                continue;
            }
            const auto known = plain.indexOf(text[at]);
            out += known < 0 ? text[at] : marked[known];
        }
        out += QString((text.size() * 2 + 4) / 5, u'·');
        return out + u']';
    }
};

QString best_for_system()
{
    const QDir folder{QString::fromLatin1(kFolder)};
    for (const QString &language : QLocale::system().uiLanguages()) {
        // "pt-BR", then "pt"
        for (QString code = language;; code.truncate(code.lastIndexOf(u'-'))) {
            if (code == u"en" || folder.exists(code + QStringLiteral(".qm")))
                return code;
            if (!code.contains(u'-'))
                break;
        }
    }
    return QStringLiteral("en");
}

} // namespace

extern "C" void reframe_language_engine(void *engine)
{
    g_engine = static_cast<QQmlEngine *>(engine);
}

namespace reframe_ui {

rust::String set_language(rust::Str wanted)
{
    QString code = QString::fromUtf8(wanted.data(), static_cast<qsizetype>(wanted.size()));
    if (code.isEmpty())
        code = best_for_system();
    QTranslator *next = nullptr;
    if (code.startsWith(u"test")) {
        next = new TestLanguage(qGuiApp);
    } else if (code != u"en") {
        next = new QTranslator(qGuiApp);
        if (!next->load(QString::fromLatin1(kFolder) + code + QStringLiteral(".qm"))) {
            delete next;
            next = nullptr;
            code = QStringLiteral("en");
        }
    }
    if (g_translator != nullptr) {
        QCoreApplication::removeTranslator(g_translator);
        delete g_translator;
    }
    g_translator = next;
    if (next != nullptr)
        QCoreApplication::installTranslator(next);
    const bool mirrored = code == u"test-rtl" || QLocale(code).textDirection() == Qt::RightToLeft;
    QGuiApplication::setLayoutDirection(mirrored ? Qt::RightToLeft : Qt::LeftToRight);
    if (g_engine != nullptr)
        g_engine->retranslate();
    return rust::String(code.toUtf8().constData());
}

rust::Vec<rust::String> languages()
{
    rust::Vec<rust::String> codes;
    codes.push_back("en");
    const QDir folder{QString::fromLatin1(kFolder)};
    for (const QString &file : folder.entryList({QStringLiteral("*.qm")}, QDir::Files, QDir::Name))
        codes.push_back(rust::String(file.chopped(3).toUtf8().constData()));
    return codes;
}

bool right_to_left()
{
    return QGuiApplication::layoutDirection() == Qt::RightToLeft;
}

rust::String translated(rust::Str text)
{
    const QByteArray source(text.data(), static_cast<qsizetype>(text.size()));
    return rust::String(QCoreApplication::translate(kFromRust, source.constData()).toUtf8().constData());
}

rust::String settings_folder(rust::Str program)
{
    QByteArray name(program.data(), static_cast<qsizetype>(program.size()));
    int count = 1;
    char *arguments[] = {name.data(), nullptr};
    const QCoreApplication app(count, arguments);
    return rust::String(QStandardPaths::writableLocation(QStandardPaths::AppConfigLocation).toUtf8().constData());
}

} // namespace reframe_ui
