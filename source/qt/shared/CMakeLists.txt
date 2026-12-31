find_package(Qt6 REQUIRED COMPONENTS Svg)
if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    find_package(Qt6 REQUIRED COMPONENTS DBus)
    find_package(KF6Config 6.33 QUIET)
endif()
find_package(KF6ColorScheme QUIET)
find_package(KF6WindowSystem QUIET)

set(DC_THEMES_DIR "${DC_REPOSITORY_ROOT}/content/themes")
file(GLOB LUCIDE_ICONS CONFIGURE_DEPENDS "${DC_REPOSITORY_ROOT}/content/icons/lucide/*.svg")
file(GLOB THEME_PRESETS CONFIGURE_DEPENDS "${DC_THEMES_DIR}/*.json" "${DC_THEMES_DIR}/*.qss")

qt_add_library(dc-qt-shared STATIC
    widgets/CollapsibleGroupBox.h
    widgets/CollapsibleGroupBox.cpp
    chrome/WindowChrome.h
    chrome/WindowChrome.cpp
    bridge/AppDataLocation.h
    bridge/RuntimeBridge.h
    bridge/RuntimeBridge.cpp
    icons/DesktopIcon.h
    icons/DesktopIcon.cpp
    theme/ThemeTypes.h
    theme/ColorContrast.h
    theme/ModernWidgetStyle.h
    theme/ModernWidgetStyle.cpp
    theme/AccessibilityStyle.h
    theme/AccessibilityStyle.cpp
    theme/AccessibilityPreferences.cpp
    theme/MaterialStyle.h
    theme/MaterialStyle.cpp
    theme/OpticalTiles.h
    theme/OpticalTiles.cpp
    theme/PaletteBuilder.h
    theme/PaletteBuilder.cpp
    theme/KdeColorScheme.h
    theme/KdeColorScheme.cpp
    theme/WindowEffects.h
    theme/WindowEffects.cpp
    theme/BackdropWidget.h
    theme/BackdropWidget.cpp
    theme/PresetCatalog.h
    theme/PresetCatalog.cpp
    theme/IconThemeCatalog.h
    theme/IconThemeCatalog.cpp
    theme/AppearanceManager.h
    theme/AppearanceManager.cpp
)

qt_add_resources(dc-qt-shared "app_icons"
    PREFIX "/icons"
    BASE "${DC_REPOSITORY_ROOT}/content/icons"
    FILES "${DC_REPOSITORY_ROOT}/content/icons/icon.png"
)

qt_add_resources(dc-qt-shared "lucide_icons"
    PREFIX "/lucide"
    BASE "${DC_REPOSITORY_ROOT}/content/icons/lucide"
    FILES ${LUCIDE_ICONS}
)

install(FILES "${DC_REPOSITORY_ROOT}/content/icons/lucide/LICENSE"
    DESTINATION share/desktop-companion/licenses RENAME lucide.txt COMPONENT management)

qt_add_resources(dc-qt-shared "theme_presets"
    PREFIX "/theme-presets"
    BASE "${DC_THEMES_DIR}"
    FILES ${THEME_PRESETS}
)

target_include_directories(dc-qt-shared PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/widgets"
    "${CMAKE_CURRENT_SOURCE_DIR}/chrome"
    "${CMAKE_CURRENT_SOURCE_DIR}/bridge"
    "${CMAKE_CURRENT_SOURCE_DIR}/icons"
    "${CMAKE_CURRENT_SOURCE_DIR}/theme"
)

target_link_libraries(dc-qt-shared PUBLIC
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    Qt6::Svg
)

if(TARGET Qt6::DBus)
    target_link_libraries(dc-qt-shared PRIVATE Qt6::DBus)
endif()

if(TARGET KF6::ConfigCore AND KF6Config_FOUND)
    target_compile_definitions(dc-qt-shared PRIVATE DC_HAVE_KWIN_CONFIG=1)
    target_link_libraries(dc-qt-shared PRIVATE KF6::ConfigCore)
endif()

if(KF6ColorScheme_FOUND)
    target_compile_definitions(dc-qt-shared PRIVATE DC_HAVE_KF6_COLORSCHEME=1)
    target_link_libraries(dc-qt-shared PRIVATE KF6::ColorScheme)
endif()

if(KF6WindowSystem_FOUND)
    target_compile_definitions(dc-qt-shared PRIVATE DC_HAVE_KF6_WINDOWSYSTEM=1)
    target_link_libraries(dc-qt-shared PRIVATE KF6::WindowSystem)
endif()
