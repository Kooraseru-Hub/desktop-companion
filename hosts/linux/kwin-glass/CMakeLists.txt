# Standalone KWin Glass effect plugin built directly from maintained source.
# Build with the host SDK and record the exact version for activation.

if(NOT CMAKE_SYSTEM_NAME STREQUAL "Linux")
    return()
endif()

find_package(ECM CONFIG QUIET)
if(NOT ECM_FOUND)
    message(FATAL_ERROR
        "Liquid Glass requires Extra CMake Modules (extra-cmake-modules). "
        "Install the package or set ECM_DIR to the directory containing ECMConfig.cmake.")
endif()

find_package(KWin 6.4 REQUIRED COMPONENTS kwineffects)
file(WRITE "${CMAKE_CURRENT_BINARY_DIR}/kwin-glass.version" "${KWin_VERSION}\n")
find_package(KDecoration3 REQUIRED)
find_package(KF6Config REQUIRED)
find_package(KF6I18n QUIET)

set(_glass_src "${CMAKE_CURRENT_SOURCE_DIR}/src")
set(_glass_gen "${CMAKE_CURRENT_BINARY_DIR}/generated")
file(MAKE_DIRECTORY "${_glass_gen}")

# Expand helper GLSL includes into core shader variants in the build directory.
file(READ "${_glass_src}/shaders/compat_core.glsl" _compat_core)
file(READ "${_glass_src}/shaders/oklab.glsl" _oklab_shader)
file(READ "${_glass_src}/shaders/snells-glass.glsl" _snells_shader)
file(READ "${_glass_src}/shaders/rim.glsl" _rim_shader)
file(READ "${_glass_src}/shaders/glass.glsl" _glass_shader)
string(REPLACE "#include \"snells-glass.glsl\"" "${_snells_shader}" _glass_shader "${_glass_shader}")
string(REPLACE "#include \"rim.glsl\"" "${_rim_shader}" _glass_shader "${_glass_shader}")

function(dc_generate_glass_shader input_name output_name)
    file(READ "${_glass_src}/shaders/${input_name}" _src)
    string(REPLACE "#include \"oklab.glsl\"" "${_oklab_shader}" _src "${_src}")
    string(REPLACE "#include \"glass.glsl\"" "${_glass_shader}" _src "${_src}")
    file(WRITE "${_glass_gen}/${output_name}" "${_compat_core}\n${_src}")
endfunction()

dc_generate_glass_shader(vertex.glsl vertex.vert)
dc_generate_glass_shader(onscreen_rounded_vertex.glsl onscreen_rounded.vert)
dc_generate_glass_shader(downsample.glsl downsample.frag)
dc_generate_glass_shader(upsample.glsl upsample.frag)
dc_generate_glass_shader(noise.glsl noise.frag)
dc_generate_glass_shader(onscreen_rounded.glsl onscreen_rounded.frag)

# Rewrite blur.qrc in the build dir to reference generated shaders cleanly.
file(READ "${_glass_src}/blur.qrc" _glass_qrc)
string(REPLACE "generated/" "${_glass_gen}/" _glass_qrc "${_glass_qrc}")
file(WRITE "${CMAKE_CURRENT_BINARY_DIR}/blur.qrc" "${_glass_qrc}")

set(_glass_kcfg_sources "")
kconfig_add_kcfg_files(_glass_kcfg_sources "${_glass_src}/blurconfig.kcfgc")
set_source_files_properties(${_glass_kcfg_sources} PROPERTIES SKIP_AUTOUIC ON)

add_library(dc-kwin-glass MODULE
    "${_glass_src}/blur.cpp"
    "${_glass_src}/settings.cpp"
    "${_glass_src}/main.cpp"
    "${CMAKE_CURRENT_BINARY_DIR}/blur.qrc"
    ${_glass_kcfg_sources}
)

set_target_properties(dc-kwin-glass PROPERTIES
    OUTPUT_NAME "kwin-glass"
    PREFIX ""
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    AUTOMOC ON
    AUTORCC ON
)

target_include_directories(dc-kwin-glass PRIVATE "${_glass_src}" "${CMAKE_CURRENT_BINARY_DIR}")
target_compile_definitions(dc-kwin-glass PRIVATE TRANSLATION_DOMAIN="kwin_effects_glass")
if(KWin_VERSION VERSION_GREATER_EQUAL 6.4.4)
    target_compile_definitions(dc-kwin-glass PRIVATE GLASS_KWIN_BACKGROUND_EFFECT)
endif()
if(KWin_VERSION VERSION_GREATER_EQUAL 6.7)
    target_compile_definitions(dc-kwin-glass PRIVATE GLASS_KWIN_67)
endif()
if(KWin_VERSION VERSION_GREATER_EQUAL 6.8)
    target_compile_definitions(dc-kwin-glass PRIVATE GLASS_KWIN_68)
endif()

target_link_libraries(dc-kwin-glass PRIVATE
    KDecoration3::KDecoration
    KF6::ConfigGui
    KWin::kwin
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    Qt6::OpenGL
    Qt6::DBus
)


install(TARGETS dc-kwin-glass LIBRARY DESTINATION bin COMPONENT management)
install(FILES "${CMAKE_CURRENT_BINARY_DIR}/kwin-glass.version"
    "${DC_REPOSITORY_ROOT}/content/themes/kwin-glass.conf"
    DESTINATION bin COMPONENT management)
install(FILES activate.sh DESTINATION bin RENAME desktop-companion-glass
    PERMISSIONS OWNER_READ OWNER_WRITE OWNER_EXECUTE GROUP_READ GROUP_EXECUTE WORLD_READ WORLD_EXECUTE
    COMPONENT management)
install(FILES LICENSE DESTINATION share/desktop-companion/licenses RENAME kwin-glass.txt COMPONENT management)
