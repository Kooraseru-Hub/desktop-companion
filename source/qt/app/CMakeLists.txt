qt_add_executable(dc-app-preview
    main.cpp
    MainWindow.h
    MainWindow.cpp
)

qt_add_resources(dc-app-preview "app_icons"
    PREFIX "/icons"
    BASE "../../desktop/icons"
    FILES "../../desktop/icons/icon.png"
)

target_link_libraries(dc-app-preview PRIVATE
    dc-qt-shared
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    Qt6::Svg
)
