//! The one QObject QML talks to. It forwards every action to `EditorState` (Qt-free, tested on its
//! own) and publishes the resulting snapshot as properties. No project logic lives here.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, snapshot)]
        #[qproperty(QString, message)]
        type Editor = super::EditorRust;

        #[qinvokable]
        #[cxx_name = "newProject"]
        fn new_project(
            self: Pin<&mut Self>,
            name: &QString,
            width: i32,
            height: i32,
            fps_num: i32,
            fps_den: i32,
        );
    }
}

use core::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use reframe_core::FrameRate;

use crate::state::EditorState;

pub struct EditorRust {
    state: EditorState,
    snapshot: QString,
    message: QString,
}

impl Default for EditorRust {
    fn default() -> Self {
        let state = EditorState::new();
        EditorRust {
            snapshot: QString::from(&state.snapshot_json()),
            message: QString::default(),
            state,
        }
    }
}

impl qobject::Editor {
    pub fn new_project(
        mut self: Pin<&mut Self>,
        name: &QString,
        width: i32,
        height: i32,
        fps_num: i32,
        fps_den: i32,
    ) {
        let result = create(
            &mut self.as_mut().rust_mut().state,
            &name.to_string(),
            [width, height, fps_num, fps_den],
        );
        match result {
            Ok(()) => {
                let json = self.as_mut().rust_mut().state.snapshot_json();
                self.as_mut().set_snapshot(QString::from(&json));
                self.as_mut().set_message(QString::default());
            }
            Err(error) => self.as_mut().set_message(QString::from(&error)),
        }
    }
}

fn create(state: &mut EditorState, name: &str, numbers: [i32; 4]) -> Result<(), String> {
    let [width, height, fps_num, fps_den] = numbers.map(|n| u32::try_from(n).unwrap_or(0));
    let rate = FrameRate::new(fps_num, fps_den).map_err(|e| e.to_string())?;
    state
        .new_project(name, width, height, rate)
        .map_err(|e| e.to_string())
}
