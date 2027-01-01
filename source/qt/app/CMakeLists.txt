set(CMAKE_AUTOUIC_SEARCH_PATHS "${CMAKE_CURRENT_SOURCE_DIR}/ui")

qt_add_executable(desktop-companion-management
    main.cpp
    MainWindow.h
    MainWindow.cpp
    EmotesPage.h
    EmotesPage.cpp
    ui/EmotesPage.ui
    RigRulesPage.h
    RigRulesPage.cpp
    ui/RigRulesPage.ui
)
target_include_directories(desktop-companion-management PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}")

find_program(CARGO_EXECUTABLE cargo REQUIRED)
set(worker_source "${CMAKE_CURRENT_SOURCE_DIR}/../material-worker")
set(worker_target "${CMAKE_BINARY_DIR}/material-worker-target")
set(worker_binary "${worker_target}/release/qt-material-worker${CMAKE_EXECUTABLE_SUFFIX}")
file(GLOB_RECURSE worker_sources CONFIGURE_DEPENDS
    "${worker_source}/src/*" "${DC_REPOSITORY_ROOT}/dependencies/vendor/liquid-rust/src/*")
add_custom_command(OUTPUT "${worker_binary}"
    COMMAND "${CARGO_EXECUTABLE}" build --locked --release --target-dir "${worker_target}" --bin qt-material-worker
    DEPENDS ${worker_sources} "${worker_source}/Cargo.toml" "${worker_source}/Cargo.lock"
        "${worker_source}/rust-toolchain.toml" "${DC_REPOSITORY_ROOT}/dependencies/vendor/liquid-rust/Cargo.toml"
    WORKING_DIRECTORY "${worker_source}" VERBATIM)
add_custom_target(dc-material-worker DEPENDS "${worker_binary}")
add_dependencies(desktop-companion-management dc-material-worker)
add_custom_target(dc-worker-runtime
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${worker_binary}" "${CMAKE_CURRENT_BINARY_DIR}/qt-material-worker${CMAKE_EXECUTABLE_SUFFIX}"
    DEPENDS dc-material-worker VERBATIM)
add_dependencies(desktop-companion-management dc-worker-runtime)
install(PROGRAMS "${worker_binary}" DESTINATION bin COMPONENT management)
install(FILES "${DC_REPOSITORY_ROOT}/dependencies/vendor/liquid-rust/LICENSE-MIT"
    "${DC_REPOSITORY_ROOT}/dependencies/vendor/liquid-rust/LICENSE-APACHE"
    DESTINATION share/desktop-companion/licenses/liquid-rust COMPONENT management)

target_link_libraries(desktop-companion-management PRIVATE
    dc-qt-shared
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    Qt6::Svg
)

option(DC_BUILD_PLASMA "Build optional Plasma DBus management integration" ON)
if(CMAKE_SYSTEM_NAME STREQUAL "Linux" AND DC_BUILD_PLASMA)
    find_package(Qt6 REQUIRED COMPONENTS DBus)
    set(plasma_qt_dir "${DC_REPOSITORY_ROOT}/hosts/linux/desktops/plasma/qt")
    target_sources(desktop-companion-management PRIVATE
        "${plasma_qt_dir}/PlasmaManagement.cpp"
        "${plasma_qt_dir}/PlasmaManagement.h"
    )
    target_include_directories(desktop-companion-management PRIVATE "${plasma_qt_dir}")
    target_compile_definitions(desktop-companion-management PRIVATE DC_ENABLE_PLASMA=1)
    target_link_libraries(desktop-companion-management PRIVATE Qt6::DBus)
endif()

install(TARGETS desktop-companion-management RUNTIME DESTINATION bin COMPONENT management)

find_package(yaml-cpp REQUIRED)
target_sources(desktop-companion-management PRIVATE HelpPage.h HelpPage.cpp AppearancePage.h AppearancePage.cpp PropertyWarning.h SidebarNavigation.h ElementPreview.h ElementPreview.cpp ElementStateEditor.h ElementStateEditor.cpp)
target_link_libraries(desktop-companion-management PRIVATE yaml-cpp::yaml-cpp)

set(app_repo "${DC_REPOSITORY_ROOT}")
find_package(Git QUIET)
if(Git_FOUND)
    execute_process(COMMAND "${GIT_EXECUTABLE}" rev-parse --short=7 HEAD
        WORKING_DIRECTORY "${app_repo}" OUTPUT_VARIABLE app_revision
        OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET)
    execute_process(COMMAND "${GIT_EXECUTABLE}" log --format=%aN HEAD
        WORKING_DIRECTORY "${app_repo}" OUTPUT_VARIABLE app_contributors ERROR_QUIET)
endif()
file(WRITE "${CMAKE_CURRENT_BINARY_DIR}/contributors.txt" "${app_contributors}")
set(walk_notice "${app_repo}/content/workshop/animations/walk.LICENSE.md")
set_source_files_properties("${CMAKE_CURRENT_BINARY_DIR}/contributors.txt" PROPERTIES QT_RESOURCE_ALIAS contributors.txt)
set_source_files_properties("${walk_notice}" PROPERTIES QT_RESOURCE_ALIAS walk.md)
qt_add_resources(desktop-companion-management "app_about"
    PREFIX "/app-about"
    FILES "${CMAKE_CURRENT_BINARY_DIR}/contributors.txt" "${walk_notice}"
)
target_compile_definitions(desktop-companion-management PRIVATE
    DC_BUILD_REVISION="${app_revision}"
)


if(BUILD_TESTING)
    target_sources(desktop-companion-management PRIVATE AppearanceProbe.h AppearanceProbe.cpp)
    target_compile_definitions(desktop-companion-management PRIVATE DC_ENABLE_APPEARANCE_PROBE=1)
endif()
install(DIRECTORY "${DC_REPOSITORY_ROOT}/content/docs/app/"
    DESTINATION share/desktop-companion/help COMPONENT management)
install(FILES "${DC_REPOSITORY_ROOT}/content/themes/LICENSES.md"
    DESTINATION share/desktop-companion/licenses RENAME themes.md COMPONENT management)
