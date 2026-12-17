qt_add_executable(dc-installer-preview
    main.cpp
    InstallerWizard.h
    InstallerWizard.cpp
)

qt_add_resources(dc-installer-preview "installer_icons"
    PREFIX "/icons"
    BASE "../../desktop/icons"
    FILES "../../desktop/icons/icon.png"
)

target_link_libraries(dc-installer-preview PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
)
