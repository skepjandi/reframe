# Links the Rust static library (crates/mobile, built by scripts/ios-build.sh) with Qt for iOS into an
# app bundle. Cargo cannot do this alone: Qt for iOS is static, so the platform plug-in and the QML
# plug-ins of the imported modules must be pulled in by Qt's CMake helpers (qt_import_plugins and
# qt_import_qml_plugins). Everything else (cxx-qt glue, QML resources) lives in the Rust archive.
cmake_minimum_required(VERSION 3.21)
project(ReframeIos LANGUAGES CXX OBJCXX)

set(REFRAME_RUST_LIB "" CACHE FILEPATH "libreframe_mobile.a for the target SDK")
if(NOT EXISTS "${REFRAME_RUST_LIB}")
    message(FATAL_ERROR "REFRAME_RUST_LIB must point at libreframe_mobile.a")
endif()

find_package(Qt6 6.9 REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2 Test)
qt_standard_project_setup()

qt_add_executable(Reframe MACOSX_BUNDLE main.mm)
# The app icon: a 1024 px opaque PNG in the asset catalog (brand sources: crates/app/assets/brand).
set(REFRAME_ASSET_CATALOG "${CMAKE_CURRENT_LIST_DIR}/Assets.xcassets")
target_sources(Reframe PRIVATE "${REFRAME_ASSET_CATALOG}")
set_source_files_properties("${REFRAME_ASSET_CATALOG}" PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
set_target_properties(Reframe PROPERTIES
    XCODE_ATTRIBUTE_ASSETCATALOG_COMPILER_APPICON_NAME AppIcon)
set_target_properties(Reframe PROPERTIES
    MACOSX_BUNDLE_GUI_IDENTIFIER org.reframe.app
    MACOSX_BUNDLE_BUNDLE_NAME Reframe
    MACOSX_BUNDLE_BUNDLE_VERSION 1
    MACOSX_BUNDLE_SHORT_VERSION_STRING 0.0.1
    XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER org.reframe.app
    XCODE_ATTRIBUTE_CODE_SIGN_STYLE Automatic
    XCODE_ATTRIBUTE_ONLY_ACTIVE_ARCH YES)

# force_load: the archive's static initialisers (cxx-qt registration, QML resources) are referenced by
# nothing the linker can see. Qt6::Test is pulled in by cxx-qt-lib's `qt_full` feature (the UI
# selftest's synthesized input lives in QtTest).
target_link_libraries(Reframe PRIVATE
    -Wl,-force_load,${REFRAME_RUST_LIB}
    Qt6::Core Qt6::Gui Qt6::Qml Qt6::Quick Qt6::QuickControls2 Qt6::Test)

# Apple frameworks the Rust archive references (a Rust staticlib keeps no link directives, so
# they must be named here): cpal's iOS backend opens CoreAudio/AudioToolbox devices and follows
# AVAudioSession interruptions/route changes.
target_link_libraries(Reframe PRIVATE
    "-Wl,-framework,CoreAudio" "-Wl,-framework,AudioToolbox" "-Wl,-framework,AVFoundation")

# The vendored LGPL FFmpeg (shared dylibs with the -reframe suffix, built by
# `cargo xtask ffmpeg --target <sdk triple>`). Cargo cannot pass it to the final link (a Rust
# staticlib keeps no link directives), so CMake links the dylibs by their install names and the
# app resolves them at runtime from <app>/Frameworks: scripts/ios-build.sh copies them there
# (invariant 7: FFmpeg is shared-linked, never folded into the executable), and the rpath makes
# the @rpath install names resolve. scripts/check-ffmpeg-bundle.sh asserts all of it on the
# finished bundle.
set(REFRAME_FFMPEG_PREFIX "" CACHE PATH "vendor/ffmpeg/<target> prefix with the LGPL FFmpeg dylibs")
if(REFRAME_FFMPEG_PREFIX)
    if(NOT EXISTS "${REFRAME_FFMPEG_PREFIX}/lib/pkgconfig/libavcodec.pc")
        message(FATAL_ERROR "REFRAME_FFMPEG_PREFIX has no FFmpeg build; run cargo xtask ffmpeg --target")
    endif()
    # The real versioned files only; the unsuffixed names are symlinks.
    file(GLOB REFRAME_FFMPEG_DYLIBS "${REFRAME_FFMPEG_PREFIX}/lib/lib*-reframe.*.dylib")
    list(FILTER REFRAME_FFMPEG_DYLIBS INCLUDE REGEX "-reframe\\.[0-9]+\\.dylib$")
    list(FILTER REFRAME_FFMPEG_DYLIBS EXCLUDE REGEX "\\.[0-9]+\\.[0-9]+\\.[0-9]+\\.dylib$")
    if(NOT REFRAME_FFMPEG_DYLIBS)
        message(FATAL_ERROR "no libav*-reframe dylibs in ${REFRAME_FFMPEG_PREFIX}/lib")
    endif()
    # The names are symlinks to the real files; their install names (@rpath/…N.dylib) are what
    # the executable records, and scripts/ios-build.sh ships those names in <app>/Frameworks.
    target_link_libraries(Reframe PRIVATE ${REFRAME_FFMPEG_DYLIBS})
    target_link_options(Reframe PRIVATE "LINKER:-rpath,@executable_path/Frameworks")
endif()
# qmlimportscanner reads the shell's QML to learn which static QML plug-ins (QtQuick, Controls, ...) to link.
set_target_properties(Reframe PROPERTIES QT_QML_IMPORT_SCANNER_EXTRA_ROOT_PATHS "${CMAKE_CURRENT_LIST_DIR}/../crates/app/qml")
qt_import_plugins(Reframe INCLUDE_BY_TYPE platforms Qt::QIOSIntegrationPlugin)
qt_import_qml_plugins(Reframe)
