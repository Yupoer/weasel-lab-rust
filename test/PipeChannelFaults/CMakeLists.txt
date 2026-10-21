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
if(MSVC)
  target_compile_options(pipe_fault_tests PRIVATE /utf-8)
endif()
target_compile_definitions(pipe_fault_tests PRIVATE UNICODE _UNICODE NOMINMAX BOOST_ALL_NO_LIB)
target_include_directories(pipe_fault_tests PRIVATE
  "${WEASEL_WORKTREE}/include" "${WEASEL_WORKTREE}/WeaselIPC" "${BOOST_INCLUDE_DIR}")
# No automatic add_test: compiling is separate from permission to execute a new binary.

add_executable(pipe_lifecycle_tests "${CMAKE_CURRENT_LIST_DIR}/pipe_lifecycle_tests.cpp")
target_compile_features(pipe_lifecycle_tests PRIVATE cxx_std_17)
target_compile_definitions(pipe_lifecycle_tests PRIVATE UNICODE _UNICODE NOMINMAX)
target_include_directories(pipe_lifecycle_tests PRIVATE "${WEASEL_WORKTREE}/include")
if(MSVC)
  target_compile_options(pipe_lifecycle_tests PRIVATE /utf-8)
endif()

# Syntax/object compilation of the production server translation unit only.
# No link, server launch, test registration or runtime action is attached.
add_library(pipe_server_compile OBJECT EXCLUDE_FROM_ALL
  "${WEASEL_WORKTREE}/WeaselIPCServer/WeaselServerImpl.cpp")
target_compile_features(pipe_server_compile PRIVATE cxx_std_17)
target_compile_definitions(pipe_server_compile PRIVATE UNICODE _UNICODE NOMINMAX BOOST_ALL_NO_LIB)
target_include_directories(pipe_server_compile PRIVATE
  "${WEASEL_WORKTREE}/include" "${WEASEL_WORKTREE}/WeaselIPCServer" "${BOOST_INCLUDE_DIR}")
if(MSVC)
  target_compile_options(pipe_server_compile PRIVATE /utf-8)
endif()

add_executable(pipe_recovery_policy_tests
  "${CMAKE_CURRENT_LIST_DIR}/pipe_recovery_policy_tests.cpp"
  "${WEASEL_WORKTREE}/WeaselIPC/PipeChannel.cpp")
target_compile_features(pipe_recovery_policy_tests PRIVATE cxx_std_17)
target_compile_definitions(pipe_recovery_policy_tests PRIVATE UNICODE _UNICODE NOMINMAX
  BOOST_ALL_NO_LIB WEASEL_PIPECHANNEL_STANDALONE_TEST)
target_include_directories(pipe_recovery_policy_tests PRIVATE
  "${WEASEL_WORKTREE}/include" "${BOOST_INCLUDE_DIR}")
if(MSVC)
  target_compile_options(pipe_recovery_policy_tests PRIVATE /utf-8)
  set_property(TARGET pipe_recovery_policy_tests PROPERTY MSVC_RUNTIME_LIBRARY MultiThreaded)
endif()

add_library(pipe_client_compile OBJECT EXCLUDE_FROM_ALL
  "${WEASEL_WORKTREE}/WeaselIPC/WeaselClientImpl.cpp")
target_compile_features(pipe_client_compile PRIVATE cxx_std_17)
target_compile_definitions(pipe_client_compile PRIVATE UNICODE _UNICODE BOOST_ALL_NO_LIB)
target_include_directories(pipe_client_compile PRIVATE
  "${WEASEL_WORKTREE}/include" "${WEASEL_WORKTREE}/WeaselIPC" "${BOOST_INCLUDE_DIR}")
if(MSVC)
  target_compile_options(pipe_client_compile PRIVATE /utf-8)
endif()

# Explicit target only. This executable performs actual owned synthetic pipe
# I/O and requires a separate source/binary review before any execution.
add_executable(codex_weasel_isolated_pipe_recovery_tests EXCLUDE_FROM_ALL
  "${CMAKE_CURRENT_LIST_DIR}/isolated_pipe_recovery_tests.cpp"
  "${WEASEL_WORKTREE}/WeaselIPC/PipeChannel.cpp")
target_compile_features(codex_weasel_isolated_pipe_recovery_tests PRIVATE cxx_std_17)
target_compile_definitions(codex_weasel_isolated_pipe_recovery_tests PRIVATE UNICODE _UNICODE
  NOMINMAX BOOST_ALL_NO_LIB WEASEL_PIPECHANNEL_STANDALONE_TEST)
target_include_directories(codex_weasel_isolated_pipe_recovery_tests PRIVATE
  "${WEASEL_WORKTREE}/include" "${BOOST_INCLUDE_DIR}")
target_link_libraries(codex_weasel_isolated_pipe_recovery_tests PRIVATE ole32)
if(MSVC)
  target_compile_options(codex_weasel_isolated_pipe_recovery_tests PRIVATE /utf-8)
  set_property(TARGET codex_weasel_isolated_pipe_recovery_tests PROPERTY MSVC_RUNTIME_LIBRARY MultiThreaded)
endif()
