# The NDK toolchain file, with the ABI the phone actually is.
#
# `dxil-spirv-sys` passes its own CMake settings but no `ANDROID_ABI`, so the NDK
# toolchain falls back to armeabi-v7a and then mixes `-march=armv7-a` into a build
# aimed at aarch64. Setting the two cache entries first is all that is missing.
set(ANDROID_ABI "arm64-v8a" CACHE STRING "" FORCE)
set(ANDROID_PLATFORM "android-33" CACHE STRING "" FORCE)
# The NDK is wherever this machine keeps it; `ANDROID_NDK_HOME` names it, and a
# checked-out bring-up workspace's `.android-tools` is the fallback.
if(DEFINED ENV{ANDROID_NDK_HOME})
  # A Windows path arrives with backslashes, and inside a CMake string those are
  # escapes: convert before the include, or the NDK is "not found" while sitting
  # right there.
  file(TO_CMAKE_PATH "$ENV{ANDROID_NDK_HOME}" VICTORY_NDK)
  include("${VICTORY_NDK}/build/cmake/android.toolchain.cmake")
else()
  message(FATAL_ERROR
    "android/ndk-arm64.toolchain.cmake: set ANDROID_NDK_HOME to an NDK r27c tree; "
    "it ships build/cmake/android.toolchain.cmake.")
endif()
