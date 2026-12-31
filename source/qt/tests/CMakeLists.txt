add_executable(dc-qt-style-tests style_tests.cpp)
target_link_libraries(dc-qt-style-tests PRIVATE dc-qt-shared)
add_test(NAME qt-style COMMAND dc-qt-style-tests)
set_tests_properties(qt-style PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
