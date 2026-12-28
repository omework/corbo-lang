add_executable(corbo_program program.cpp $<TARGET_OBJECTS:corbo_runtime_objects>)
target_include_directories(corbo_program PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../include")
target_compile_features(corbo_program PRIVATE cxx_std_17)
set_target_properties(corbo_program PROPERTIES
    CXX_EXTENSIONS OFF OUTPUT_NAME program
    RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/out/$<CONFIG>")
