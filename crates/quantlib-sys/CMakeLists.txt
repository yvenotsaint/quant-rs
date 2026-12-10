cmake_minimum_required(VERSION 3.15)
project(quantlib-sys CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

# ── QuantLib (vendored) ────────────────────────────────────────────────────
# Assumes the QuantLib source lives at vendor/quantlib/ (git submodule).
set(QL_BUILD_TEST_SUITE OFF CACHE BOOL "" FORCE)
set(QL_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(QL_BUILD_BOND OFF CACHE BOOL "" FORCE)
add_subdirectory(vendor/quantlib QuantLib EXCLUDE_FROM_ALL)

# ── Wrapper library ────────────────────────────────────────────────────────
add_library(ql_wrapper STATIC src/ql_wrapper.cc)
target_include_directories(ql_wrapper PRIVATE vendor/quantlib/ql)
target_link_libraries(ql_wrapper PRIVATE QuantLib)
