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
        icons/lucide/person-ellipse.svg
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
)
