//! The player does not wait for thumbnails: Qt itself loads the pictures here, without a window.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cxx_qt_lib::{QByteArray, QQmlApplicationEngine, QUrl};
use reframe_app::app_args::gui_application_with_args;
use reframe_app::providers::set_active_hub;
use reframe_core::{Project, Ticks};
use reframe_session::events::Events;
use reframe_session::preview::{FrameProvider, MediaContext, ProviderHub, Request};

unsafe extern "C" {
    /// Defined in `cpp/frame_provider.cpp`.
    fn reframe_register_image_providers(engine: *mut c_void);
}

/// First a picture that is made on the thread of the thumbnails, then one there that is never done
/// with another waiting behind it, and then the one of the player.
const SCENE: &str = r#"
import QtQuick
Item {
    Image {
        asynchronous: true
        source: "image://thumbs/stock/waves"
        onStatusChanged: {
            if (status === Image.Error || (status === Image.Ready && implicitWidth < 2))
                Qt.exit(2)
            else if (status === Image.Ready) {
                strip.source = "image://thumbs/clip/1/8/40/0"
                waiting.source = "image://thumbs/clip/2/8/40/0"
                begun.start()
            }
        }
    }
    Image { id: strip; asynchronous: true }
    Image { id: waiting; asynchronous: true }
    Timer { id: begun; interval: 300; onTriggered: player.source = "image://frames/1" }
    Image {
        id: player
        asynchronous: true
        cache: false
        onStatusChanged: {
            if (status === Image.Error)
                Qt.exit(3)
            else if (status === Image.Ready)
                Qt.exit(strip.status === Image.Loading && waiting.status === Image.Loading ? 0 : 4)
        }
    }
    Timer { interval: 10000; running: true; onTriggered: Qt.exit(1) }
}
"#;

fn main() {
    // SAFETY: nothing has started a thread yet that could read the environment.
    unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    let mut app = gui_application_with_args(["pictures"]);

    let preview = FrameProvider::start(Events::new().sink());
    let request = Request {
        project: Arc::new(Project::untitled()),
        root: PathBuf::from("."),
        time: Ticks::ZERO,
        scale: 0.05,
        use_proxies: false,
        playing: true,
        scopes: false,
        hdr: false,
        marks: false,
        cutout: None,
        window: None,
    };
    let shown = preview.request(request).unwrap();
    preview.wait_for(shown, Duration::from_secs(20)).unwrap();
    let context = Arc::new(Mutex::new(MediaContext::default()));
    let hub = ProviderHub::new(preview.reader(), Arc::clone(&context));
    set_active_hub(Some(hub));

    let mut engine = QQmlApplicationEngine::new();
    // SAFETY: the pointer is the live engine, and the application exists.
    unsafe { reframe_register_image_providers(engine.as_mut_ptr().cast()) };
    // A thumbnail needs the project first, and gets it only when this is let go.
    let held = context.lock().unwrap();
    let scene = QByteArray::from(SCENE.as_bytes());
    engine.pin_mut().load_data(&scene, &QUrl::default());
    let code = app.pin_mut().exec();
    drop(held);
    // What is still waiting is given up, and both go without a crash.
    drop(engine);
    drop(app);
    set_active_hub(None);

    let why = match code {
        0 => return println!("the player did not wait for the thumbnails"),
        1 => "the player waited for the thumbnails",
        2 => "the provider of the thumbnails gave no picture",
        3 => "the provider of the player gave no picture",
        _ => "the thumbnails were not in the making, so this showed nothing",
    };
    panic!("{why}");
}
