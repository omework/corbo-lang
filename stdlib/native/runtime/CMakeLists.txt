cmake_minimum_required(VERSION 3.16)
project(corbo_runtime LANGUAGES C CXX)
find_package(Threads REQUIRED)
# Use one shared image when the host and other dynamic modules call Corbo.
# A standalone executable can keep the default static target.
add_library(corbo_runtime src/platform.cpp src/memory.cpp src/async.cpp src/boot.cpp)
if(WIN32 AND BUILD_SHARED_LIBS)
  set_target_properties(corbo_runtime PROPERTIES WINDOWS_EXPORT_ALL_SYMBOLS ON)
  target_compile_definitions(corbo_runtime INTERFACE CORBO_RUNTIME_DLL_IMPORT)
endif()
target_include_directories(corbo_runtime PUBLIC include)
target_compile_features(corbo_runtime PUBLIC cxx_std_17)
target_link_libraries(corbo_runtime PUBLIC Threads::Threads)
add_executable(corbo_runtime_tests tests/runtime.cpp)
target_link_libraries(corbo_runtime_tests PRIVATE corbo_runtime)
enable_testing()
add_test(NAME corbo_runtime COMMAND corbo_runtime_tests)
add_executable(corbo_runtime_c_abi tests/c_abi.c)
target_link_libraries(corbo_runtime_c_abi PRIVATE corbo_runtime)
add_test(NAME corbo_runtime_c_abi COMMAND corbo_runtime_c_abi)

set_tests_properties(corbo_runtime corbo_runtime_c_abi PROPERTIES TIMEOUT 30)

# Build the peer as a separate module only when both sides can link one runtime.
if(BUILD_SHARED_LIBS)
  add_library(corbo_runtime_peer SHARED tests/peer.cpp)
  target_link_libraries(corbo_runtime_peer PRIVATE corbo_runtime)
  set_target_properties(corbo_runtime_peer PROPERTIES WINDOWS_EXPORT_ALL_SYMBOLS ON)
  add_executable(corbo_runtime_host tests/host.cpp)
  target_link_libraries(corbo_runtime_host PRIVATE corbo_runtime corbo_runtime_peer)
  add_test(NAME corbo_runtime_host COMMAND corbo_runtime_host)
  set_tests_properties(corbo_runtime_host PROPERTIES TIMEOUT 30)
endif()
include(GNUInstallDirs)
install(TARGETS corbo_runtime
    ARCHIVE DESTINATION ${CMAKE_INSTALL_LIBDIR}
    LIBRARY DESTINATION ${CMAKE_INSTALL_LIBDIR}
    RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
install(FILES include/corbo/runtime.h include/corbo/runtime.hpp include/corbo/boot.hpp include/corbo/sync.hpp
    include/corbo/sequence.hpp include/corbo/vector.hpp DESTINATION ${CMAKE_INSTALL_INCLUDEDIR}/corbo)
