qt_add_executable(desktop-companion-radial
    main.cpp
    RadialWidget.h
    RadialWidget.cpp
)

target_link_libraries(desktop-companion-radial PRIVATE
    dc-qt-shared
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    Qt6::Svg
)

find_package(LayerShellQt QUIET)
if(LayerShellQt_FOUND)
    target_link_libraries(desktop-companion-radial PRIVATE LayerShellQt::Interface)
    target_compile_definitions(desktop-companion-radial PRIVATE HAVE_LAYER_SHELL_QT=1)
endif()

install(TARGETS desktop-companion-radial RUNTIME DESTINATION bin COMPONENT management)
