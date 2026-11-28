# Sourced by the mobile and packaging scripts: where Qt and the Android NDK are.
# Qt kits are installed outside the repository by scripts/install-qt.sh (aqtinstall).
export REFRAME_QT_VERSION="${REFRAME_QT_VERSION:-6.9.3}"
export REFRAME_QT_ROOT="${REFRAME_QT_ROOT:-$HOME/Qt}"
export REFRAME_QT_KITS="$REFRAME_QT_ROOT/$REFRAME_QT_VERSION"
export ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}"
export ANDROID_HOME="$ANDROID_SDK_ROOT"
# Qt 6.9 documents NDK r27c (27.2.x); r27b (27.1.x) is what the development machine has and works.
export ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-$ANDROID_SDK_ROOT/ndk/27.1.12297006}"
export ANDROID_API_LEVEL=28
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
