cmake_minimum_required(VERSION 3.20)
project(weasel_pipe_fault_tests LANGUAGES CXX)
if(NOT WIN32)
  message(FATAL_ERROR "This test compiles Windows declarations; use isolated Windows")
endif()
set(WEASEL_WORKTREE "" CACHE PATH "Reviewed IPC worktree; never the installed IME")
if(NOT EXISTS "${WEASEL_WORKTREE}/WeaselIPC/PipeChannel.cpp")
  message(FATAL_ERROR "Pass -DWEASEL_WORKTREE=<absolute reviewed source path>")
endif()
find_path(BOOST_INCLUDE_DIR boost/interprocess/streams/bufferstream.hpp
  HINTS "${BOOST_ROOT}" REQUIRED)
add_executable(pipe_fault_tests "${CMAKE_CURRENT_LIST_DIR}/pipe_fault_tests.cpp")
target_compile_features(pipe_fault_tests PRIVATE cxx_std_17)
target_compile_definitions(pipe_fault_tests PRIVATE UNICODE _UNICODE NOMINMAX BOOST_ALL_NO_LIB)
target_include_directories(pipe_fault_tests PRIVATE
  "${WEASEL_WORKTREE}/include" "${WEASEL_WORKTREE}/WeaselIPC" "${BOOST_INCLUDE_DIR}")
# No automatic add_test: compiling is separate from permission to execute a new binary.
