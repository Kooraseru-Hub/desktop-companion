qt_add_executable(dc-radial-preview
    main.cpp
    RadialWidget.h
    RadialWidget.cpp
)

qt_add_resources(dc-radial-preview "radial_icons"
    PREFIX "/icons"
    BASE "../../desktop/icons"
    FILES "../../desktop/icons/icon.png"
)

target_link_libraries(dc-radial-preview PRIVATE
    dc-qt-shared
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    Qt6::Svg
)

find_package(LayerShellQt QUIET)
if(LayerShellQt_FOUND)
    target_link_libraries(dc-radial-preview PRIVATE LayerShellQt::Interface)
    target_compile_definitions(dc-radial-preview PRIVATE HAVE_LAYER_SHELL_QT=1)
endif()
