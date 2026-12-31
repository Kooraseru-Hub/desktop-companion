#pragma once

#include <QCache>
#include <QColor>
#include <QImage>
#include <QPointer>
#include <QProcess>
#include <QQueue>
#include <QSet>
#include <QTimer>
#include <QVariantList>
#include <QVariantMap>

class QWidget;

class OpticalTiles final : public QObject
{
    Q_OBJECT

public:
    enum class Backend { Gpu };
    enum class Finish : quint32 { Regular, Clear, Tinted };
    struct Track {
        Qt::Orientation orientation = Qt::Horizontal;
        bool inverted = false;
        qreal thickness = 0.0;
        QColor unfilled;
        QColor filled;
    };

    OpticalTiles();
    ~OpticalTiles() override;

    static QString workerExecutablePath();
    static QVariantList listAdapters();

    void setBackend(Backend backend);
    void setPreferredAdapter(const QString &adapterId);
    QString preferredAdapter() const { return m_preferredAdapter; }
    QVariantMap activeStatus() const { return m_activeStatus; }

    QImage tile(QSize size, qreal scale, qreal radius, const QColor &plate, const QColor &accent,
                Finish finish, bool dark, bool pressed, qreal surfaceGloss, qreal edgeGloss, qreal lightAngle, qreal highlightSpread, qreal edgeShade,
                QWidget *widget, const Track &track);
    int gpuTiles() const { return m_gpuTiles; }
    qint64 workerPid() const { return m_process.processId(); }
    bool gpuAvailable() const { return m_available && !m_failed; }
    bool hasFailure() const { return !m_available || m_failed; }
    QString failureComponent() const { return m_failureComponent; }
    QString failureError() const { return m_failureError; }
    QStringList unavailableCapabilities() const { return m_unavailableCapabilities; }
    bool usesGpu() const { return true; }

signals:
    void statusChanged();
    void initializationFailed(const QString &component, const QString &error, const QStringList &capabilities);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    void recordFailure(const QString &component, const QString &error, const QStringList &capabilities);
    void dispatch();
    void acceptTile();
    void readWorkerStderr();
    void stop();
    void repaintConsumers();

    Backend m_backend = Backend::Gpu;
    QString m_preferredAdapter;
    QVariantMap m_activeStatus;
    QString m_failureComponent;
    QString m_failureError;
    QStringList m_unavailableCapabilities;
    QByteArray m_stderrBuffer;
    QProcess m_process;
    QTimer m_idle;
    QTimer m_jobTimeout;
    QTimer m_repaint;
    QPointer<QWidget> m_window;
    QList<QPointer<QWidget>> m_consumers;
    QCache<QByteArray, QImage> m_gpu{6 * 1024 * 1024};
    QQueue<QByteArray> m_pending;
    QSet<QByteArray> m_waiting;
    QByteArray m_job;
    QByteArray m_pixels;
    bool m_available = false;
    bool m_failed = false;
    bool m_stopping = false;
    int m_gpuTiles = 0;
};
