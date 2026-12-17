cmake_minimum_required(VERSION 3.22)
project(DesktopCompanionQtPreview LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Widgets Svg Qml Quick QuickControls2)

qt_standard_project_setup(REQUIRES 6.5)

add_subdirectory(shared)
add_subdirectory(installer)
add_subdirectory(app)
add_subdirectory(radial)
