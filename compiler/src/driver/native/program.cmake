if(CORBO_LIBRARY_BUILD)
    add_library(corbo_program STATIC program.cpp $<TARGET_OBJECTS:corbo_runtime_objects>)
    set_target_properties(corbo_program PROPERTIES PREFIX "" SUFFIX ".a"
        ARCHIVE_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/out/$<CONFIG>")
else()
    add_executable(corbo_program program.cpp $<TARGET_OBJECTS:corbo_runtime_objects>)
endif()
target_include_directories(corbo_program PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../include")
target_compile_features(corbo_program PRIVATE cxx_std_17)
set_target_properties(corbo_program PROPERTIES
    CXX_EXTENSIONS OFF OUTPUT_NAME program
    RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/out/$<CONFIG>")
