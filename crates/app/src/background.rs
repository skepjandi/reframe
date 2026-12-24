//! Work that goes on when the user leaves the app: an export, the agent, a download.
//!
//! Phones pause an app that is out of sight. One mechanism asks for more time for all of it:
//!
//! * Android: a foreground service with a notification (`android/package/src/surf/reframe/WorkService.java`,
//!   through `cpp/background_android.cpp`).
//! * iOS 26: a continued processing task, which the system shows (`ios/background_work.mm`). Before
//!   that, the half minute every app gets.
//! * Desktops need nothing.
//!
//! The time can end at any moment. Then everything is stopped in good order, as if the user had
//! pressed *Stop*, and the user is told. What the notifications say never names anything in a
//! project: they show on a locked screen.

use std::sync::atomic::{AtomicBool, Ordering};

use reframe_session::export_job::{ExportState, ExportStatus};

/// What runs at the moment, as far as the user would miss it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Running {
    /// Steps done and to do. Without a total, nobody knows how long it takes.
    pub export: Option<(u64, u64)>,
    pub agent: Option<(u64, u64)>,
    /// The agent waits for an answer of the user.
    pub asks: bool,
}

impl Running {
    pub fn new(export: &ExportStatus, agent: Option<(u64, u64)>, asks: bool) -> Running {
        let exporting = export.state == ExportState::Running;
        Running {
            export: exporting.then_some((export.done, export.total)),
            agent,
            asks,
        }
    }

    fn work(&self) -> Option<Work> {
        // The agent waits for its own export, so that one's progress is the true one.
        let (title, (done, total)) = match (self.export, self.agent) {
            (Some(steps), _) => ("Exporting your video", steps),
            (None, Some(steps)) => ("The agent is editing", steps),
            (None, None) => return None,
        };
        let percent = (done.min(total) * 100).checked_div(total);
        Some(Work {
            title,
            kinds: i32::from(self.agent.is_some()) * AGENT
                + i32::from(self.export.is_some()) * EXPORT,
            // It is not done before it ends.
            percent: percent.map_or(-1, |percent| i32::try_from(percent.min(99)).unwrap_or(-1)),
        })
    }
}

const AGENT: i32 = 1;
const EXPORT: i32 = 2;

/// What the system shows while the app is out of sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    pub title: &'static str,
    pub kinds: i32,
    /// -1 when it is not known.
    pub percent: i32,
}

pub trait Platform {
    /// Begins or changes what is shown. It begins only while the app is in front.
    fn show(&mut self, work: &Work);
    /// Tells the user something if the app is not in front.
    fn tell(&mut self, text: &str);
    fn end(&mut self);
}

/// Follows what runs and tells the platform about every change.
pub struct Background<P> {
    platform: P,
    before: Running,
    shown: Option<Work>,
}

impl<P: Platform> Background<P> {
    pub fn new(platform: P) -> Background<P> {
        Background {
            platform,
            before: Running::default(),
            shown: None,
        }
    }

    pub fn update(&mut self, now: Running, export: ExportState) {
        if now == self.before {
            return;
        }
        let before = std::mem::replace(&mut self.before, now);
        // First the news, then the end: without the task, the app may not get to say it.
        if now.asks && !before.asks {
            self.platform.tell("The agent has a question");
        }
        // An export of the agent is a step of its work, not the end of it.
        if before.export.is_some() && now.export.is_none() && now.agent.is_none() {
            self.platform.tell(match export {
                ExportState::Finished => "Your video is ready",
                _ => "The export did not finish",
            });
        } else if before.agent.is_some() && now.agent.is_none() {
            self.platform.tell("The agent is done. Have a look");
        }
        let work = now.work();
        if work == self.shown {
            return;
        }
        match &work {
            Some(work) => self.platform.show(work),
            None => self.platform.end(),
        }
        self.shown = work;
    }

    /// The time is over, and what ran was stopped.
    pub fn paused(&mut self) {
        self.platform.tell("Paused. Open reframe to go on");
    }
}

/// Who ended the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    User,
    /// The system wants the time back. On iOS this is also what the user's *Stop* looks like.
    System,
}

static BY_USER: AtomicBool = AtomicBool::new(false);
static BY_SYSTEM: AtomicBool = AtomicBool::new(false);
static WAKE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// `wake` is called, on any thread, when there is something for [`take_stop`].
pub fn on_stop(wake: impl Fn() + Send + Sync + 'static) {
    // One window for the life of the process.
    let _ = WAKE.set(Box::new(wake));
}

pub fn take_stop() -> Option<Stop> {
    let (user, system) = (
        BY_USER.swap(false, Ordering::Relaxed),
        BY_SYSTEM.swap(false, Ordering::Relaxed),
    );
    match (user, system) {
        (true, _) => Some(Stop::User),
        (_, true) => Some(Stop::System),
        _ => None,
    }
}

/// The platform's answer: *Stop* was pressed, or the time is over. Called on any thread.
#[unsafe(no_mangle)]
pub extern "C" fn reframe_background_stopped(by_system: bool) {
    let flag = if by_system { &BY_SYSTEM } else { &BY_USER };
    flag.store(true, Ordering::Relaxed);
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

/// The system this runs on.
pub struct System;

#[cfg(any(target_os = "ios", target_os = "android"))]
mod native {
    use std::ffi::{CString, c_char};

    unsafe extern "C" {
        fn reframe_background_show(title: *const c_char, kinds: i32, percent: i32);
        fn reframe_background_tell(text: *const c_char);
        fn reframe_background_end();
    }

    pub fn show(title: &str, kinds: i32, percent: i32) {
        let Ok(title) = CString::new(title) else {
            return;
        };
        // SAFETY: the platform glue linked into this binary copies the NUL-terminated text before it
        // returns, and has no other preconditions.
        unsafe { reframe_background_show(title.as_ptr(), kinds, percent) }
    }

    pub fn tell(text: &str) {
        let Ok(text) = CString::new(text) else { return };
        // SAFETY: as in `show`.
        unsafe { reframe_background_tell(text.as_ptr()) }
    }

    pub fn end() {
        // SAFETY: takes nothing and has no preconditions.
        unsafe { reframe_background_end() }
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
impl Platform for System {
    fn show(&mut self, work: &Work) {
        native::show(work.title, work.kinds, work.percent);
    }

    fn tell(&mut self, text: &str) {
        native::tell(text);
    }

    fn end(&mut self) {
        native::end();
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
impl Platform for System {
    fn show(&mut self, _: &Work) {}
    fn tell(&mut self, _: &str) {}
    fn end(&mut self) {}
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[derive(Default)]
    struct Log(Vec<String>);

    impl Platform for Log {
        fn show(&mut self, work: &Work) {
            self.0
                .push(format!("{} {} {}", work.title, work.kinds, work.percent));
        }
        fn tell(&mut self, text: &str) {
            self.0.push(format!("tell: {text}"));
        }
        fn end(&mut self) {
            self.0.push("end".into());
        }
    }

    fn told(background: &mut Background<Log>, now: Running, export: ExportState) -> Vec<String> {
        background.update(now, export);
        std::mem::take(&mut background.platform.0)
    }

    #[test]
    fn an_export_shows_its_progress_and_says_when_it_is_ready() {
        let mut background = Background::new(Log::default());
        let at = |done| Running {
            export: Some((done, 1000)),
            ..Running::default()
        };
        let running = ExportState::Running;
        let shown = |percent: i32| vec![format!("Exporting your video 2 {percent}")];
        assert_eq!(told(&mut background, at(0), running), shown(0));
        // One whole step more, not every frame.
        assert!(told(&mut background, at(9), running).is_empty());
        assert_eq!(told(&mut background, at(10), running), shown(1));
        assert_eq!(told(&mut background, at(1000), running), shown(99));
        let none = Running::default();
        let ended = told(&mut background, none, ExportState::Finished);
        assert_eq!(ended, ["tell: Your video is ready", "end"]);
        assert!(told(&mut background, none, ExportState::Finished).is_empty());
    }

    #[test]
    fn an_export_of_the_agent_is_a_part_of_its_work() {
        let mut background = Background::new(Log::default());
        let agent = Running {
            agent: Some((0, 0)),
            ..Running::default()
        };
        let idle = ExportState::Idle;
        let shown = told(&mut background, agent, idle);
        assert_eq!(shown, ["The agent is editing 1 -1"]);
        let asks = Running {
            asks: true,
            ..agent
        };
        let asked = told(&mut background, asks, idle);
        assert_eq!(asked, ["tell: The agent has a question"]);
        let both = Running {
            export: Some((1, 2)),
            ..agent
        };
        let shown = told(&mut background, both, ExportState::Running);
        assert_eq!(shown, ["Exporting your video 3 50"]);
        let after = Running {
            agent: Some((2, 3)),
            ..Running::default()
        };
        let shown = told(&mut background, after, ExportState::Finished);
        assert_eq!(shown, ["The agent is editing 1 66"]);
        let ended = told(&mut background, Running::default(), ExportState::Finished);
        assert_eq!(ended, ["tell: The agent is done. Have a look", "end"]);
    }

    #[test]
    fn a_stop_is_taken_once_and_the_users_counts_more() {
        reframe_background_stopped(true);
        reframe_background_stopped(false);
        assert_eq!((take_stop(), take_stop()), (Some(Stop::User), None));
        reframe_background_stopped(true);
        assert_eq!((take_stop(), take_stop()), (Some(Stop::System), None));
    }
}
