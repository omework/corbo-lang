cmake_minimum_required(VERSION 3.21)
project(AwesomeMath LANGUAGES CXX)

add_library(arithmetic STATIC arithmetic.cpp)
add_library(geometry STATIC geometry.cpp)
target_include_directories(geometry PUBLIC include)
target_link_libraries(geometry PRIVATE arithmetic)
