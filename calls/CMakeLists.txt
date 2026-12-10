# cheip-calls: tgcalls (Telegram's call engine) on Alpine's tg_owt (WebRTC),
# one small program. The list of tgcalls files comes from Telegram Desktop's
# own build of the same version (tools/calls_sources.py writes sources.cmake).
cmake_minimum_required(VERSION 3.20)
project(cheip_calls CXX C)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

find_package(PkgConfig REQUIRED)
find_package(tg_owt REQUIRED)
pkg_check_modules(DEPS REQUIRED IMPORTED_TARGET libavcodec libavformat libavutil libswscale libswresample openssl opus rnnoise zlib)

include(${CMAKE_BINARY_DIR}/sources.cmake)
add_executable(cheip-calls cheip-calls.cpp ${TGCALLS_SOURCES})
target_include_directories(cheip-calls PRIVATE ${TGCALLS_DIR} ${TGCALLS_DIR}/tgcalls ${TGCALLS_DIR}/macos/Sources/BroadcastAudio)
target_compile_definitions(cheip-calls PRIVATE TGCALLS_USE_STD_OPTIONAL WEBRTC_APP_TDESKTOP RTC_ENABLE_H265 RTC_ENABLE_VP9 TGCALLS_ENABLE_OPUS_DRED)
target_compile_options(cheip-calls PRIVATE -Wno-deprecated-declarations -Wno-unused-function -Wno-ambiguous-reversed-operator -Wno-deprecated-volatile -Wno-unqualified-std-cast-call)
target_link_libraries(cheip-calls PRIVATE tg_owt::tg_owt PkgConfig::DEPS pthread)
