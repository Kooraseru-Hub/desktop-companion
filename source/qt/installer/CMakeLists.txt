qt_add_executable(desktop-companion-setup
    main.cpp
    DesktopComponents.h
    DesktopComponents.cpp
    InstallerWizard.h
    InstallerWizard.cpp
)

target_link_libraries(desktop-companion-setup PRIVATE
    dc-qt-shared
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
)

install(TARGETS desktop-companion-setup RUNTIME DESTINATION . COMPONENT setup)
