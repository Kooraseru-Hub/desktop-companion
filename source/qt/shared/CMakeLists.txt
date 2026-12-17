qt_add_library(dc-qt-shared STATIC
    bridge/RuntimeBridge.h
    bridge/RuntimeBridge.cpp
    icons/LucideIcon.h
    icons/LucideIcon.cpp
)

qt_add_resources(dc-qt-shared "lucide_icons"
    PREFIX "/lucide"
    BASE "icons/lucide"
    FILES
        icons/lucide/arrow-left.svg
        icons/lucide/folder-open.svg
        icons/lucide/monitor.svg
        icons/lucide/music.svg
        icons/lucide/pause.svg
        icons/lucide/play.svg
        icons/lucide/plus.svg
        icons/lucide/rotate-ccw.svg
        icons/lucide/settings.svg
        icons/lucide/square.svg
        icons/lucide/trash-2.svg
        icons/lucide/users.svg
        icons/lucide/volume-2.svg
        icons/lucide/volume-x.svg
)

target_include_directories(dc-qt-shared PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/bridge"
    "${CMAKE_CURRENT_SOURCE_DIR}/icons"
)

target_link_libraries(dc-qt-shared PUBLIC
    Qt6::Core
    Qt6::Gui
    Qt6::Svg
    Qt6::Qml
    Qt6::Quick
)

set_source_files_properties(qml/DesktopCompanion/Theme.qml PROPERTIES
    QT_QML_SINGLETON_TYPE TRUE
)

qt_add_qml_module(dc-qt-shared
    URI DesktopCompanion
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    QML_FILES
        qml/DesktopCompanion/Theme.qml
        qml/DesktopCompanion/DcButton.qml
        qml/DesktopCompanion/DcCard.qml
        qml/DesktopCompanion/DcHeader.qml
        qml/DesktopCompanion/DcSectionLabel.qml
        qml/DesktopCompanion/DcSwitch.qml
)
