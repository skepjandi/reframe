# Links the Rust static library (crates/mobile, built by scripts/ios-build.sh) with Qt for iOS into an
# app bundle. Cargo cannot do this alone: Qt for iOS is static, so the platform plug-in and the QML
# plug-ins of the imported modules must be pulled in by Qt's CMake helpers (qt_import_plugins and
# qt_import_qml_plugins). Everything else (cxx-qt glue, QML resources) lives in the Rust archive.
cmake_minimum_required(VERSION 3.21)
project(ReframeIos LANGUAGES CXX OBJCXX)

set(REFRAME_RUST_LIB "" CACHE FILEPATH "libreframe_mobile.a for the target SDK")
set(REFRAME_VERSION "1.2.1" CACHE STRING "CFBundleShortVersionString (the Cargo version; scripts/ios-build.sh passes it)")
set(REFRAME_BUILD "1" CACHE STRING "CFBundleVersion: an integer that increases on every store upload")
if(NOT EXISTS "${REFRAME_RUST_LIB}")
    message(FATAL_ERROR "REFRAME_RUST_LIB must point at libreframe_mobile.a")
endif()

find_package(Qt6 6.9 REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2 Svg Test)
qt_standard_project_setup()

qt_add_executable(Reframe MACOSX_BUNDLE main.mm media_picker.mm share.mm background_work.mm device.mm)
# The Objective-C objects are reference-counted by ARC.
set_source_files_properties(media_picker.mm share.mm background_work.mm device.mm PROPERTIES COMPILE_FLAGS "-fobjc-arc")
# The app icon: a 1024 px opaque PNG in the asset catalog (brand sources: crates/app/assets/brand).
set(REFRAME_ASSET_CATALOG "${CMAKE_CURRENT_LIST_DIR}/Assets.xcassets")
target_sources(Reframe PRIVATE "${REFRAME_ASSET_CATALOG}")
set_source_files_properties("${REFRAME_ASSET_CATALOG}" PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
# What the app does with the APIs that Apple wants a reason for; App Store Connect refuses an app without it.
set(REFRAME_PRIVACY_MANIFEST "${CMAKE_CURRENT_LIST_DIR}/PrivacyInfo.xcprivacy")
target_sources(Reframe PRIVATE "${REFRAME_PRIVACY_MANIFEST}")
set_source_files_properties("${REFRAME_PRIVACY_MANIFEST}" PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
set_target_properties(Reframe PROPERTIES
    XCODE_ATTRIBUTE_ASSETCATALOG_COMPILER_APPICON_NAME AppIcon)
set_target_properties(Reframe PROPERTIES
    MACOSX_BUNDLE_GUI_IDENTIFIER surf.reframe
    MACOSX_BUNDLE_BUNDLE_NAME reframe
    MACOSX_BUNDLE_BUNDLE_VERSION ${REFRAME_BUILD}
    MACOSX_BUNDLE_SHORT_VERSION_STRING ${REFRAME_VERSION}
    XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER surf.reframe
    XCODE_ATTRIBUTE_CODE_SIGN_STYLE Automatic
    XCODE_ATTRIBUTE_ONLY_ACTIVE_ARCH YES)

# force_load: the archive's static initialisers (cxx-qt registration, QML resources) are referenced by
# nothing the linker can see. Qt6::Test is pulled in by cxx-qt-lib's `qt_full` feature (the UI
# selftest's synthesized input lives in QtTest).
target_link_libraries(Reframe PRIVATE
    -Wl,-force_load,${REFRAME_RUST_LIB}
    Qt6::Core Qt6::Gui Qt6::Qml Qt6::Quick Qt6::QuickControls2 Qt6::Test)

# Apple frameworks the Rust archive and media_picker.mm reference (a Rust staticlib keeps no link
# directives, so they must be named here): cpal's iOS backend opens CoreAudio/AudioToolbox devices
# and follows AVAudioSession interruptions/route changes; PhotosUI is the photo picker, Photos takes finished exports;
# BackgroundTasks and UserNotifications let work go on without the app in front; Accelerate
# provides the vDSP routines whisper.cpp's ggml (reframe-ai's speech model) calls.
target_link_libraries(Reframe PRIVATE
    "-Wl,-framework,CoreAudio" "-Wl,-framework,AudioToolbox" "-Wl,-framework,AVFoundation"
    "-Wl,-framework,PhotosUI" "-Wl,-framework,Photos" "-Wl,-framework,Accelerate"
    "-Wl,-framework,BackgroundTasks" "-Wl,-framework,UserNotifications")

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
    # The real versioned files only; the unsuffixed names are symlinks. cargo xtask ffmpeg rewrote
    # their install names to @rpath/<name>.framework/<name>, which is what the executable records.
    file(GLOB REFRAME_FFMPEG_DYLIBS "${REFRAME_FFMPEG_PREFIX}/lib/lib*-reframe.*.dylib")
    list(FILTER REFRAME_FFMPEG_DYLIBS INCLUDE REGEX "-reframe\\.[0-9]+\\.dylib$")
    list(FILTER REFRAME_FFMPEG_DYLIBS EXCLUDE REGEX "\\.[0-9]+\\.[0-9]+\\.[0-9]+\\.dylib$")
    if(NOT REFRAME_FFMPEG_DYLIBS)
        message(FATAL_ERROR "no libav*-reframe dylibs in ${REFRAME_FFMPEG_PREFIX}/lib")
    endif()
    # iOS does not support standalone third-party .dylib files in an app, only frameworks (Apple,
    # "Placing content in a bundle"), so the app embeds the <name>.framework bundles that
    # cargo xtask ffmpeg assembled under <prefix>/Frameworks. Xcode copies them into
    # <app>/Frameworks and signs them with the app (embedding after the build would break the
    # signature of an archive); scripts/check-ffmpeg-bundle.sh asserts it on the finished bundle.
    file(GLOB REFRAME_FFMPEG_FRAMEWORKS LIST_DIRECTORIES true "${REFRAME_FFMPEG_PREFIX}/Frameworks/lib*-reframe.framework")
    if(NOT REFRAME_FFMPEG_FRAMEWORKS)
        message(FATAL_ERROR "no FFmpeg frameworks in ${REFRAME_FFMPEG_PREFIX}/Frameworks; run cargo xtask ffmpeg --target <ios triple>")
    endif()
    target_link_libraries(Reframe PRIVATE ${REFRAME_FFMPEG_DYLIBS})
    set_target_properties(Reframe PROPERTIES
        SKIP_BUILD_RPATH ON
        XCODE_EMBED_FRAMEWORKS "${REFRAME_FFMPEG_FRAMEWORKS}"
        XCODE_EMBED_FRAMEWORKS_CODE_SIGN_ON_COPY ON)
    target_link_options(Reframe PRIVATE "LINKER:-rpath,@executable_path/Frameworks")
endif()
# qmlimportscanner reads the shell's QML to learn which static QML plug-ins (QtQuick, Controls, ...) to link.
set_target_properties(Reframe PROPERTIES QT_QML_IMPORT_SCANNER_EXTRA_ROOT_PATHS "${CMAKE_CURRENT_LIST_DIR}/../crates/app/qml")
# The icon set is SVG data URLs: Qt Quick needs the qsvg image plug-in, which static Qt links only when named.
qt_import_plugins(Reframe INCLUDE_BY_TYPE platforms Qt::QIOSIntegrationPlugin INCLUDE Qt6::QSvgPlugin)
qt_import_qml_plugins(Reframe)
