#include "OpticalTiles.h"

#include <QApplication>
#include <QDataStream>
#include <QDir>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMainWindow>
#include <QPainter>
#include <QtEndian>
#include <utility>

namespace {

constexpr quint32 kProtocol = 0x34474344;
constexpr qsizetype kMaxPending = 32;

QByteArray encodeTile(QSize size, qreal scale, qreal radius, const QColor &plate, const QColor &accent,
                      OpticalTiles::Finish finish, bool dark, bool pressed, qreal surfaceGloss, qreal edgeGloss, qreal lightAngle, qreal highlightSpread, qreal edgeShade,
                      const OpticalTiles::Track &track)
{
    QByteArray key;
    QDataStream stream(&key, QIODeviceBase::WriteOnly);
    stream.setByteOrder(QDataStream::LittleEndian);
    stream << kProtocol << quint32(size.width()) << quint32(size.height())
           << quint32(qRound(scale * 100)) << quint32(qRound(radius * 100))
           << quint32(plate.rgb()) << quint32(accent.rgb()) << static_cast<quint32>(finish)
           << quint32((dark ? 1 : 0) | (pressed ? 2 : 0)) << quint32(qRound(surfaceGloss * 100))
           << quint32((track.orientation == Qt::Vertical ? 1 : 0) | (track.inverted ? 2 : 0))
           << quint32(qRound(track.thickness * scale * 100))
           << quint32(track.unfilled.rgb()) << quint32(track.filled.rgb())
           << quint32(qRound(edgeGloss * 100)) << quint32(qRound(lightAngle) % 360)
           << quint32(qRound(highlightSpread * 100)) << quint32(qRound(edgeShade * 100));
    return key;
}

} // namespace

QString OpticalTiles::workerExecutablePath()
{
    return QDir(QCoreApplication::applicationDirPath()).filePath(
#ifdef Q_OS_WIN
        QStringLiteral("qt-material-worker.exe")
#else
        QStringLiteral("qt-material-worker")
#endif
    );
}

QVariantList OpticalTiles::listAdapters()
{
    const QString program = workerExecutablePath();
    if (!QFileInfo(program).isExecutable())
        return {};
    QProcess probe;
    probe.start(program, {QStringLiteral("--list-adapters")});
    if (!probe.waitForFinished(3000) || probe.exitStatus() != QProcess::NormalExit || probe.exitCode() != 0)
        return {};
    const QJsonDocument doc = QJsonDocument::fromJson(probe.readAllStandardOutput());
    return doc.isArray() ? doc.array().toVariantList() : QVariantList{};
}

OpticalTiles::OpticalTiles()
{
    const auto program = workerExecutablePath();
    m_process.setProgram(program);
    m_available = QFileInfo(program).isExecutable();
    if (!m_available) {
        recordFailure(QStringLiteral("qt-material-worker"),
                      QStringLiteral("Optical worker executable missing or not executable: %1").arg(program),
                      {QStringLiteral("specularHighlights"), QStringLiteral("edgeGloss"),
                       QStringLiteral("controlRefraction"), QStringLiteral("controlLighting")});
    }
    m_process.setProcessChannelMode(QProcess::SeparateChannels);
    connect(&m_process, &QProcess::started, this, &OpticalTiles::dispatch);
    connect(&m_process, &QProcess::readyReadStandardOutput, this, &OpticalTiles::acceptTile);
    connect(&m_process, &QProcess::readyReadStandardError, this, &OpticalTiles::readWorkerStderr);
    connect(&m_process, &QProcess::errorOccurred, this, [this](QProcess::ProcessError) {
        if (!m_stopping) {
            recordFailure(QStringLiteral("qt-material-worker"),
                          m_process.errorString().isEmpty()
                              ? QStringLiteral("Optical worker failed to start")
                              : m_process.errorString(),
                          {QStringLiteral("specularHighlights"), QStringLiteral("edgeGloss"),
                           QStringLiteral("controlRefraction"), QStringLiteral("controlLighting")});
            m_activeStatus = {{QStringLiteral("verified"), false},
                              {QStringLiteral("requestedId"), m_preferredAdapter},
                              {QStringLiteral("fallbackReason"), m_failureError}};
            emit statusChanged();
            stop();
            repaintConsumers();
        }
    });
    connect(&m_process, &QProcess::finished, this, [this](int exitCode, QProcess::ExitStatus status) {
        readWorkerStderr();
        if (!m_stopping && (exitCode != 0 || status == QProcess::CrashExit || !m_job.isEmpty())) {
            recordFailure(QStringLiteral("qt-material-worker"),
                          QStringLiteral("Optical worker exited abnormally (code=%1, crash=%2)")
                              .arg(exitCode)
                              .arg(status == QProcess::CrashExit ? QStringLiteral("true") : QStringLiteral("false")),
                          {QStringLiteral("specularHighlights"), QStringLiteral("edgeGloss"),
                           QStringLiteral("controlRefraction"), QStringLiteral("controlLighting")});
            m_job.clear();
            m_pending.clear();
            m_waiting.clear();
            emit statusChanged();
            repaintConsumers();
        }
        m_stopping = false;
        dispatch();
    });
    m_idle.setSingleShot(true);
    m_idle.setInterval(4000);
    connect(&m_idle, &QTimer::timeout, this, &OpticalTiles::stop);
    m_jobTimeout.setSingleShot(true);
    m_jobTimeout.setInterval(8000);
    connect(&m_jobTimeout, &QTimer::timeout, this, [this] {
        recordFailure(QStringLiteral("qt-material-worker"),
                      QStringLiteral("Optical worker timed out waiting for GPU tile"),
                      {QStringLiteral("specularHighlights"), QStringLiteral("edgeGloss"),
                       QStringLiteral("controlRefraction"), QStringLiteral("controlLighting")});
        stop();
        m_process.kill();
        repaintConsumers();
    });
    m_repaint.setSingleShot(true);
    m_repaint.setInterval(16);
    connect(&m_repaint, &QTimer::timeout, this, &OpticalTiles::repaintConsumers);
}

OpticalTiles::~OpticalTiles()
{
    stop();
    if (m_process.state() != QProcess::NotRunning && !m_process.waitForFinished(150)) {
        m_process.kill();
        m_process.waitForFinished(150);
    }
}

void OpticalTiles::recordFailure(const QString &component, const QString &error, const QStringList &capabilities)
{
    m_failed = true;
    m_failureComponent = component;
    m_failureError = error;
    m_unavailableCapabilities = capabilities;
    QJsonObject payload;
    payload.insert(QStringLiteral("component"), component);
    payload.insert(QStringLiteral("error"), error);
    payload.insert(QStringLiteral("unavailableCapabilities"), QJsonArray::fromStringList(capabilities));
    qCritical().noquote() << QStringLiteral("DC_LIQUID_GLASS_ERROR:")
                          + QString::fromUtf8(QJsonDocument(payload).toJson(QJsonDocument::Compact));
    emit initializationFailed(component, error, capabilities);
}

void OpticalTiles::setBackend(Backend backend)
{
    m_backend = backend;
}

void OpticalTiles::setPreferredAdapter(const QString &adapterId)
{
    const QString normalized = adapterId.trimmed();
    if (m_preferredAdapter == normalized)
        return;
    m_preferredAdapter = normalized;
    m_failed = false;
    m_failureComponent.clear();
    m_failureError.clear();
    m_unavailableCapabilities.clear();
    m_gpu.clear();
    m_activeStatus.clear();
    m_stderrBuffer.clear();
    stop();
    emit statusChanged();
    repaintConsumers();
}

void OpticalTiles::readWorkerStderr()
{
    m_stderrBuffer.append(m_process.readAllStandardError());
    int newline = -1;
    while ((newline = m_stderrBuffer.indexOf('\n')) >= 0) {
        const QByteArray line = m_stderrBuffer.left(newline).trimmed();
        m_stderrBuffer.remove(0, newline + 1);
        constexpr char kPrefix[] = "DC_OPTICAL_STATUS:";
        if (line.startsWith(kPrefix)) {
            const QJsonDocument doc = QJsonDocument::fromJson(line.mid(sizeof(kPrefix) - 1));
            if (doc.isObject()) {
                m_activeStatus = doc.object().toVariantMap();
                emit statusChanged();
            }
        } else if (!line.isEmpty()) {
            qWarning().noquote() << QString::fromUtf8(line);
        }
    }
}

QImage OpticalTiles::tile(QSize size, qreal scale, qreal radius, const QColor &plate, const QColor &accent,
                          Finish finish, bool dark, bool pressed, qreal surfaceGloss, qreal edgeGloss, qreal lightAngle, qreal highlightSpread, qreal edgeShade,
                          QWidget *widget,
                          const Track &track)
{
    if (!gpuAvailable() || size.width() < 3 || size.height() < 3
        || size.width() > 1000 || size.height() > 168 || scale < 1.0 || scale > 4.0)
        return {};
    const QByteArray key = encodeTile(size, scale, radius, plate, accent, finish, dark, pressed,
                                      surfaceGloss, edgeGloss, lightAngle, highlightSpread, edgeShade, track);
    if (const auto *cached = m_gpu.object(key))
        return *cached;
    auto *window = widget ? qobject_cast<QMainWindow *>(widget->window()) : nullptr;
    if (!window || !window->isVisible() || window->isMinimized())
        return {};
    if (m_window != window) {
        if (m_window)
            m_window->removeEventFilter(this);
        m_window = window;
        m_window->installEventFilter(this);
    }
    if (!m_consumers.contains(widget))
        m_consumers.append(widget);
    if (!m_waiting.contains(key) && m_pending.size() < kMaxPending) {
        m_waiting.insert(key);
        m_pending.enqueue(key);
        dispatch();
    }
    // No CPU raster or QPainter fallback: wait for the real GPU tile.
    return {};
}

bool OpticalTiles::eventFilter(QObject *watched, QEvent *event)
{
    if (watched == m_window && (event->type() == QEvent::Hide || event->type() == QEvent::Close
        || (event->type() == QEvent::WindowStateChange && m_window->isMinimized())))
        stop();
    return false;
}

void OpticalTiles::dispatch()
{
    if (m_stopping || m_backend != Backend::Gpu || m_pending.isEmpty() || !m_job.isEmpty())
        return;
    if (m_process.state() == QProcess::NotRunning) {
        QStringList args;
        if (!m_preferredAdapter.isEmpty())
            args << QStringLiteral("--adapter") << m_preferredAdapter;
        m_process.setArguments(args);
        m_stderrBuffer.clear();
        m_jobTimeout.start();
        m_process.start();
        return;
    }
    if (m_process.state() == QProcess::Starting)
        return;
    m_idle.stop();
    m_jobTimeout.start();
    m_job = m_pending.dequeue();
    m_process.write(m_job);
}

void OpticalTiles::acceptTile()
{
    const auto pixels = m_process.readAllStandardOutput();
    if (m_job.isEmpty())
        return;
    m_pixels.append(pixels);
    const quint32 width = qFromLittleEndian<quint32>(m_job.constData() + 4);
    const quint32 height = qFromLittleEndian<quint32>(m_job.constData() + 8);
    const qsizetype size = qsizetype(width) * height * 4;
    if (m_pixels.size() < size)
        return;
    if (m_pixels.size() != size) {
        recordFailure(QStringLiteral("qt-material-worker"),
                      QStringLiteral("Optical worker returned %1 bytes, expected %2")
                          .arg(m_pixels.size())
                          .arg(size),
                      {QStringLiteral("specularHighlights"), QStringLiteral("edgeGloss"),
                       QStringLiteral("controlRefraction"), QStringLiteral("controlLighting")});
        stop();
        repaintConsumers();
        return;
    }
    m_jobTimeout.stop();
    QImage image(reinterpret_cast<const uchar *>(m_pixels.constData()), int(width), int(height),
                 QImage::Format_RGBA8888);
    const qreal scale = qFromLittleEndian<quint32>(m_job.constData() + 12) / 100.0;
    image.setDevicePixelRatio(scale);
    m_gpu.insert(m_job, new QImage(image.convertToFormat(QImage::Format_ARGB32_Premultiplied)), size);
    ++m_gpuTiles;
    m_waiting.remove(m_job);
    m_job.clear();
    m_pixels.clear();
    m_repaint.start();
    if (m_pending.isEmpty())
        m_idle.start();
    else
        dispatch();
}

void OpticalTiles::stop()
{
    m_idle.stop();
    m_jobTimeout.stop();
    m_pending.clear();
    m_waiting.clear();
    m_job.clear();
    m_pixels.clear();
    if (m_process.state() != QProcess::NotRunning) {
        m_stopping = true;
        m_process.closeWriteChannel();
    }
}

void OpticalTiles::repaintConsumers()
{
    for (auto widget : std::exchange(m_consumers, {})) {
        if (widget)
            widget->update();
    }
}
