//! Sound effects and music loops that are made here, from short recipes, when somebody uses one. So
//! they take no space in the app, and nobody else has a right to them.
//!
//! A recipe is a list of voices: a wave or noise that glides from one pitch to another, through a
//! filter that moves, with a rise and a decay. Loops are four bars of chords with a beat. What reaches
//! over the end of a loop is added to its beginning, so there is no seam.

use std::f64::consts::{PI, TAU};

use reframe_frame::Audio;

use crate::error::Result;
use crate::loudness::measure;

pub const RATE: u32 = 48_000;
/// How loud every effect is where it is loudest, and every loop as a whole.
const LUFS: f64 = -18.0;
/// The true peak that no sound goes beyond, whatever its loudness is then.
const PEAK_DB: f64 = -1.0;

/// What a list shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Item {
    /// `sfx/ding`, `beds/calm-bed`.
    pub key: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// To search for, besides the name.
    pub words: &'static str,
    /// It can be repeated without a seam.
    pub loops: bool,
}

#[derive(Clone, Copy)]
enum Wave {
    Sine,
    Triangle,
    Saw,
    /// A struck bell: partials that are no harmonics.
    Bell,
    Noise,
}

#[derive(Clone, Copy)]
struct Voice {
    wave: Wave,
    /// From and to, in Hz.
    hz: [f64; 2],
    /// Seconds until most of the way is done; 0 glides evenly over the whole length.
    glide: f64,
    at: f64,
    length: f64,
    attack: f64,
    /// Seconds until it has a third of its volume; 0 swells evenly instead.
    decay: f64,
    gain: f64,
    /// The middle of the band that is let through, from and to, in Hz.
    band: Option<[f64; 2]>,
    /// How narrow the band is.
    q: f64,
    /// From left, -1, to right, 1.
    pan: [f64; 2],
}

const V: Voice = Voice {
    wave: Wave::Sine,
    hz: [440.0, 440.0],
    glide: 0.0,
    at: 0.0,
    length: 0.5,
    attack: 0.002,
    decay: 0.1,
    gain: 1.0,
    band: None,
    q: 0.8,
    pan: [0.0, 0.0],
};

/// Noise through a band, for everything that is air.
const N: Voice = Voice {
    wave: Wave::Noise,
    band: Some([1000.0, 1000.0]),
    ..V
};

struct Effect {
    item: Item,
    /// How much of a small room is around it, 0 to 1.
    room: f64,
    voices: &'static [Voice],
}

const fn item(
    key: &'static str,
    name: &'static str,
    group: &'static str,
    words: &'static str,
) -> Item {
    Item {
        key,
        name,
        group,
        words,
        loops: false,
    }
}

const MOVE: &str = "Movement";
const CLICK: &str = "Clicks";
const POP: &str = "Pops";
const HIT: &str = "Hits";
const RISE: &str = "Tension";
const BELL: &str = "Bells";
const OTHER: &str = "Things";

#[rustfmt::skip]
const EFFECTS: &[Effect] = &[
    // ---- movement: noise whose band passes by
    Effect { item: item("sfx/whoosh", "Whoosh", MOVE, "transition swipe air"), room: 0.1, voices: &[
        Voice { length: 0.7, attack: 0.3, decay: 0.12, band: Some([400.0, 2600.0]), glide: 0.18, pan: [-0.5, 0.5], ..N }] },
    Effect { item: item("sfx/whoosh-soft", "Soft whoosh", MOVE, "transition gentle air"), room: 0.15, voices: &[
        Voice { length: 0.9, attack: 0.4, decay: 0.16, band: Some([250.0, 1100.0]), q: 0.6, pan: [-0.3, 0.3], ..N }] },
    Effect { item: item("sfx/whoosh-deep", "Deep whoosh", MOVE, "transition heavy low"), room: 0.2, voices: &[
        Voice { length: 1.1, attack: 0.5, decay: 0.2, band: Some([90.0, 420.0]), q: 0.9, ..N },
        Voice { hz: [48.0, 72.0], length: 1.1, attack: 0.5, decay: 0.2, gain: 0.5, ..V }] },
    Effect { item: item("sfx/swish", "Swish", MOVE, "quick swipe cut fast"), room: 0.05, voices: &[
        Voice { length: 0.28, attack: 0.09, decay: 0.05, band: Some([1800.0, 5200.0]), q: 1.1, pan: [-0.7, 0.7], ..N }] },
    Effect { item: item("sfx/swoosh-up", "Swoosh up", MOVE, "appear enter rise"), room: 0.1, voices: &[
        Voice { length: 0.5, attack: 0.32, decay: 0.05, band: Some([300.0, 4200.0]), q: 1.4, ..N },
        Voice { hz: [220.0, 880.0], length: 0.5, attack: 0.3, decay: 0.05, gain: 0.12, ..V }] },
    Effect { item: item("sfx/swoosh-down", "Swoosh down", MOVE, "leave exit fall"), room: 0.1, voices: &[
        Voice { length: 0.55, attack: 0.05, decay: 0.16, band: Some([4200.0, 260.0]), q: 1.4, ..N },
        Voice { hz: [880.0, 180.0], length: 0.5, attack: 0.05, decay: 0.12, gain: 0.12, ..V }] },
    Effect { item: item("sfx/fly-by", "Fly by", MOVE, "pass car doppler"), room: 0.15, voices: &[
        Voice { wave: Wave::Saw, hz: [190.0, 120.0], glide: 0.25, length: 1.3, attack: 0.55, decay: 0.2, gain: 0.35, band: Some([900.0, 350.0]), pan: [-1.0, 1.0], ..V },
        Voice { length: 1.3, attack: 0.55, decay: 0.22, band: Some([1500.0, 500.0]), pan: [-1.0, 1.0], ..N }] },
    Effect { item: item("sfx/page-turn", "Page turn", MOVE, "paper book slide"), room: 0.05, voices: &[
        Voice { length: 0.35, attack: 0.15, decay: 0.06, band: Some([2500.0, 5500.0]), q: 0.5, gain: 0.8, ..N },
        Voice { at: 0.24, length: 0.2, attack: 0.005, decay: 0.03, band: Some([3500.0, 1800.0]), q: 0.6, ..N }] },
    // ---- clicks
    Effect { item: item("sfx/click", "Click", CLICK, "button mouse"), room: 0.0, voices: &[
        Voice { hz: [1900.0, 1700.0], length: 0.05, attack: 0.0005, decay: 0.006, ..V },
        Voice { length: 0.02, attack: 0.0003, decay: 0.002, band: Some([5000.0, 5000.0]), gain: 0.5, ..N }] },
    Effect { item: item("sfx/tap", "Tap", CLICK, "touch finger screen"), room: 0.05, voices: &[
        Voice { hz: [420.0, 260.0], glide: 0.01, length: 0.08, attack: 0.001, decay: 0.014, ..V },
        Voice { length: 0.03, attack: 0.0005, decay: 0.004, band: Some([1800.0, 1800.0]), gain: 0.4, ..N }] },
    Effect { item: item("sfx/tick", "Tick", CLICK, "clock small"), room: 0.05, voices: &[
        Voice { hz: [3200.0, 3000.0], length: 0.03, attack: 0.0003, decay: 0.004, ..V }] },
    Effect { item: item("sfx/switch-on", "Switch on", CLICK, "toggle enable"), room: 0.03, voices: &[
        Voice { hz: [700.0, 700.0], length: 0.05, attack: 0.0005, decay: 0.008, ..V },
        Voice { at: 0.06, hz: [1050.0, 1050.0], length: 0.07, attack: 0.0005, decay: 0.012, ..V }] },
    Effect { item: item("sfx/switch-off", "Switch off", CLICK, "toggle disable"), room: 0.03, voices: &[
        Voice { hz: [1050.0, 1050.0], length: 0.05, attack: 0.0005, decay: 0.008, ..V },
        Voice { at: 0.06, hz: [700.0, 700.0], length: 0.07, attack: 0.0005, decay: 0.012, ..V }] },
    Effect { item: item("sfx/key-press", "Key press", CLICK, "keyboard type"), room: 0.03, voices: &[
        Voice { length: 0.03, attack: 0.0005, decay: 0.005, band: Some([2600.0, 2200.0]), ..N },
        Voice { at: 0.07, length: 0.04, attack: 0.0005, decay: 0.006, band: Some([1500.0, 1300.0]), gain: 0.6, ..N }] },
    Effect { item: item("sfx/shutter", "Camera shutter", CLICK, "photo picture snap"), room: 0.08, voices: &[
        Voice { length: 0.05, attack: 0.0005, decay: 0.012, band: Some([3400.0, 2000.0]), q: 0.5, ..N },
        Voice { at: 0.09, length: 0.09, attack: 0.001, decay: 0.02, band: Some([2200.0, 1200.0]), q: 0.5, gain: 0.9, ..N }] },
    // ---- pops
    Effect { item: item("sfx/pop", "Pop", POP, "appear bubble enter"), room: 0.03, voices: &[
        Voice { hz: [760.0, 120.0], glide: 0.035, length: 0.12, attack: 0.001, decay: 0.025, ..V }] },
    Effect { item: item("sfx/pop-up", "Pop up", POP, "appear bright enter"), room: 0.03, voices: &[
        Voice { hz: [240.0, 920.0], glide: 0.03, length: 0.12, attack: 0.002, decay: 0.03, ..V }] },
    Effect { item: item("sfx/bubble", "Bubble", POP, "water drop cute"), room: 0.1, voices: &[
        Voice { hz: [320.0, 980.0], length: 0.14, attack: 0.006, decay: 0.045, ..V },
        Voice { at: 0.09, hz: [480.0, 1300.0], length: 0.1, attack: 0.006, decay: 0.03, gain: 0.5, ..V }] },
    Effect { item: item("sfx/drop", "Water drop", POP, "drip plop"), room: 0.35, voices: &[
        Voice { hz: [1500.0, 620.0], glide: 0.02, length: 0.2, attack: 0.001, decay: 0.03, ..V },
        Voice { at: 0.05, hz: [700.0, 1150.0], glide: 0.04, length: 0.2, attack: 0.004, decay: 0.05, gain: 0.7, ..V }] },
    Effect { item: item("sfx/blip", "Blip", POP, "computer game short"), room: 0.03, voices: &[
        Voice { wave: Wave::Triangle, hz: [990.0, 990.0], length: 0.07, attack: 0.001, decay: 0.03, ..V }] },
    Effect { item: item("sfx/boing", "Boing", POP, "spring bounce funny"), room: 0.08, voices: &[
        Voice { wave: Wave::Triangle, hz: [140.0, 330.0], glide: 0.09, length: 0.5, attack: 0.002, decay: 0.13, ..V },
        Voice { hz: [290.0, 640.0], glide: 0.12, length: 0.5, attack: 0.002, decay: 0.09, gain: 0.35, ..V }] },
    // ---- hits
    Effect { item: item("sfx/impact", "Impact", HIT, "hit strong punch"), room: 0.15, voices: &[
        Voice { hz: [150.0, 42.0], glide: 0.05, length: 0.7, attack: 0.001, decay: 0.12, ..V },
        Voice { length: 0.2, attack: 0.0005, decay: 0.025, band: Some([2400.0, 500.0]), q: 0.5, gain: 0.8, ..N }] },
    Effect { item: item("sfx/boom", "Boom", HIT, "cinematic trailer deep"), room: 0.5, voices: &[
        Voice { hz: [92.0, 31.0], glide: 0.16, length: 1.8, attack: 0.003, decay: 0.45, ..V },
        Voice { length: 1.2, attack: 0.002, decay: 0.16, band: Some([500.0, 90.0]), q: 0.5, gain: 0.7, ..N }] },
    Effect { item: item("sfx/thud", "Thud", HIT, "drop heavy dull"), room: 0.06, voices: &[
        Voice { hz: [110.0, 52.0], glide: 0.03, length: 0.3, attack: 0.001, decay: 0.05, ..V },
        Voice { length: 0.1, attack: 0.001, decay: 0.012, band: Some([420.0, 260.0]), gain: 0.7, ..N }] },
    Effect { item: item("sfx/snap", "Snap", HIT, "finger quick"), room: 0.12, voices: &[
        Voice { length: 0.09, attack: 0.0004, decay: 0.009, band: Some([2300.0, 1900.0]), q: 1.6, ..N }] },
    Effect { item: item("sfx/clap", "Clap", HIT, "hands applause"), room: 0.2, voices: &[
        Voice { length: 0.02, attack: 0.0005, decay: 0.006, band: Some([1300.0, 1300.0]), q: 1.0, ..N },
        Voice { at: 0.011, length: 0.02, attack: 0.0005, decay: 0.006, band: Some([1400.0, 1400.0]), q: 1.0, ..N },
        Voice { at: 0.022, length: 0.16, attack: 0.0005, decay: 0.035, band: Some([1250.0, 1100.0]), q: 0.9, ..N }] },
    Effect { item: item("sfx/slam", "Slam", HIT, "door title stamp"), room: 0.25, voices: &[
        Voice { hz: [190.0, 55.0], glide: 0.03, length: 0.5, attack: 0.0005, decay: 0.08, ..V },
        Voice { length: 0.3, attack: 0.0005, decay: 0.04, band: Some([1500.0, 220.0]), q: 0.4, gain: 1.1, ..N }] },
    // ---- tension
    Effect { item: item("sfx/riser", "Riser", RISE, "build up tension before"), room: 0.15, voices: &[
        Voice { hz: [70.0, 970.0], length: 1.6, attack: 1.5, decay: 0.0, gain: 0.4, ..V },
        Voice { wave: Wave::Saw, hz: [70.0, 970.0], length: 1.6, attack: 1.5, decay: 0.0, gain: 0.1, band: Some([500.0, 4000.0]), ..V },
        Voice { length: 1.6, attack: 1.5, decay: 0.0, band: Some([300.0, 6000.0]), q: 0.7, gain: 0.8, ..N }] },
    Effect { item: item("sfx/riser-short", "Short riser", RISE, "build up quick before"), room: 0.1, voices: &[
        Voice { hz: [180.0, 1400.0], length: 0.7, attack: 0.65, decay: 0.0, gain: 0.35, ..V },
        Voice { length: 0.7, attack: 0.65, decay: 0.0, band: Some([600.0, 7000.0]), q: 0.8, ..N }] },
    Effect { item: item("sfx/swell", "Reverse swell", RISE, "reversed cymbal before cut"), room: 0.1, voices: &[
        Voice { length: 1.2, attack: 1.17, decay: 0.0, band: Some([5200.0, 6400.0]), q: 0.5, ..N },
        Voice { wave: Wave::Bell, hz: [520.0, 520.0], length: 1.2, attack: 1.17, decay: 0.0, gain: 0.12, ..V }] },
    Effect { item: item("sfx/downer", "Downer", RISE, "fall after drop release"), room: 0.3, voices: &[
        Voice { hz: [620.0, 45.0], length: 1.5, attack: 0.01, decay: 0.5, gain: 0.6, ..V },
        Voice { length: 1.5, attack: 0.01, decay: 0.4, band: Some([3000.0, 150.0]), q: 0.6, gain: 0.6, ..N }] },
    Effect { item: item("sfx/heartbeat", "Heartbeat", RISE, "suspense pulse"), room: 0.08, voices: &[
        Voice { hz: [74.0, 44.0], glide: 0.04, length: 0.25, attack: 0.004, decay: 0.05, ..V },
        Voice { at: 0.24, hz: [66.0, 40.0], glide: 0.04, length: 0.3, attack: 0.004, decay: 0.06, gain: 0.75, ..V }] },
    // ---- bells
    Effect { item: item("sfx/ding", "Ding", BELL, "bell notice idea"), room: 0.2, voices: &[
        Voice { wave: Wave::Bell, hz: [1568.0, 1568.0], length: 1.1, decay: 0.24, ..V }] },
    Effect { item: item("sfx/chime-up", "Chime up", BELL, "good positive hello"), room: 0.25, voices: &[
        Voice { wave: Wave::Bell, hz: [784.0, 784.0], length: 0.6, decay: 0.16, ..V },
        Voice { wave: Wave::Bell, at: 0.11, hz: [1175.0, 1175.0], length: 0.9, decay: 0.22, ..V }] },
    Effect { item: item("sfx/chime-down", "Chime down", BELL, "bye end closing"), room: 0.25, voices: &[
        Voice { wave: Wave::Bell, hz: [1175.0, 1175.0], length: 0.6, decay: 0.16, ..V },
        Voice { wave: Wave::Bell, at: 0.13, hz: [784.0, 784.0], length: 0.9, decay: 0.24, ..V }] },
    Effect { item: item("sfx/success", "Success", BELL, "right correct win done"), room: 0.2, voices: &[
        Voice { wave: Wave::Triangle, hz: [523.3, 523.3], length: 0.3, decay: 0.09, ..V },
        Voice { wave: Wave::Triangle, at: 0.09, hz: [659.3, 659.3], length: 0.3, decay: 0.09, ..V },
        Voice { wave: Wave::Triangle, at: 0.18, hz: [784.0, 784.0], length: 0.6, decay: 0.18, ..V }] },
    Effect { item: item("sfx/wrong", "Wrong", BELL, "error false no fail"), room: 0.05, voices: &[
        Voice { wave: Wave::Saw, hz: [196.0, 196.0], length: 0.16, attack: 0.004, decay: 0.2, gain: 0.5, band: Some([700.0, 700.0]), ..V },
        Voice { wave: Wave::Saw, at: 0.18, hz: [147.0, 147.0], length: 0.3, attack: 0.004, decay: 0.2, gain: 0.5, band: Some([600.0, 600.0]), ..V }] },
    Effect { item: item("sfx/notice", "Notification", BELL, "message phone alert"), room: 0.12, voices: &[
        Voice { hz: [880.0, 880.0], length: 0.2, decay: 0.06, ..V },
        Voice { at: 0.12, hz: [1320.0, 1320.0], length: 0.4, decay: 0.11, ..V }] },
    Effect { item: item("sfx/sparkle", "Sparkle", BELL, "magic glitter stars"), room: 0.4, voices: &[
        Voice { wave: Wave::Bell, hz: [2093.0, 2093.0], length: 0.4, decay: 0.09, gain: 0.7, pan: [-0.6, -0.6], ..V },
        Voice { wave: Wave::Bell, at: 0.07, hz: [2637.0, 2637.0], length: 0.4, decay: 0.09, gain: 0.6, pan: [0.4, 0.4], ..V },
        Voice { wave: Wave::Bell, at: 0.15, hz: [3136.0, 3136.0], length: 0.4, decay: 0.1, gain: 0.6, pan: [-0.2, -0.2], ..V },
        Voice { wave: Wave::Bell, at: 0.22, hz: [4186.0, 4186.0], length: 0.5, decay: 0.12, gain: 0.5, pan: [0.6, 0.6], ..V }] },
    // ---- things
    Effect { item: item("sfx/glitch", "Glitch", OTHER, "digital error distortion"), room: 0.0, voices: &[
        Voice { wave: Wave::Saw, hz: [1200.0, 300.0], length: 0.05, attack: 0.0005, decay: 0.05, gain: 0.5, ..V },
        Voice { at: 0.06, length: 0.04, attack: 0.0005, decay: 0.05, band: Some([4000.0, 4000.0]), ..N },
        Voice { wave: Wave::Saw, at: 0.12, hz: [90.0, 2400.0], length: 0.05, attack: 0.0005, decay: 0.05, gain: 0.5, ..V },
        Voice { at: 0.18, length: 0.09, attack: 0.0005, decay: 0.04, band: Some([1500.0, 6000.0]), q: 2.0, ..N }] },
    Effect { item: item("sfx/static", "Static", OTHER, "television radio noise"), room: 0.0, voices: &[
        Voice { length: 0.6, attack: 0.01, decay: 0.9, band: Some([3000.0, 3000.0]), q: 0.3, ..N }] },
    Effect { item: item("sfx/tape-stop", "Tape stop", OTHER, "slow down pause"), room: 0.02, voices: &[
        Voice { wave: Wave::Saw, hz: [330.0, 28.0], length: 0.8, attack: 0.004, decay: 0.7, gain: 0.5, band: Some([1600.0, 200.0]), ..V }] },
    Effect { item: item("sfx/coin", "Coin", OTHER, "money game price"), room: 0.12, voices: &[
        Voice { wave: Wave::Triangle, hz: [988.0, 988.0], length: 0.08, decay: 0.09, ..V },
        Voice { wave: Wave::Triangle, at: 0.075, hz: [1319.0, 1319.0], length: 0.6, decay: 0.16, ..V }] },
];

struct Loop {
    item: Item,
    beats_per_minute: f64,
    /// One for each bar, as MIDI notes from the bass up.
    chords: [[u8; 4]; 4],
    pad: f64,
    /// Broken chords in quavers.
    pluck: f64,
    bass: f64,
    /// Sixteen steps of a bar each; `x` is a stroke.
    kick: &'static str,
    snare: &'static str,
    hat: &'static str,
}

const fn bed(key: &'static str, name: &'static str, words: &'static str) -> Item {
    Item {
        key,
        name,
        group: "Music loops",
        words,
        loops: true,
    }
}

const REST: &str = "................";

#[rustfmt::skip]
const LOOPS: &[Loop] = &[
    Loop { item: bed("beds/calm-bed", "Calm", "quiet soft relax"), beats_per_minute: 72.0, pad: 1.0, pluck: 0.0, bass: 0.35,
        chords: [[48, 55, 64, 74], [45, 52, 60, 71], [41, 48, 57, 67], [43, 50, 59, 69]], kick: REST, snare: REST, hat: REST },
    Loop { item: bed("beds/warm-bed", "Warm", "story interview soft"), beats_per_minute: 80.0, pad: 0.7, pluck: 0.45, bass: 0.4,
        chords: [[41, 57, 60, 64], [48, 55, 60, 64], [38, 57, 60, 65], [46, 53, 58, 62]], kick: REST, snare: REST, hat: REST },
    Loop { item: bed("beds/bright-bed", "Bright", "happy light morning"), beats_per_minute: 104.0, pad: 0.35, pluck: 0.8, bass: 0.4,
        chords: [[48, 64, 67, 72], [43, 62, 67, 71], [45, 60, 64, 69], [41, 60, 65, 69]], kick: "x.......x.......", snare: REST, hat: "....x.......x..." },
    Loop { item: bed("beds/sunny-bed", "Sunny", "summer travel holiday"), beats_per_minute: 112.0, pad: 0.3, pluck: 0.75, bass: 0.55,
        chords: [[50, 66, 69, 74], [45, 64, 69, 73], [47, 62, 66, 71], [43, 62, 67, 71]], kick: "x...x...x...x...", snare: "....x.......x...", hat: "..x...x...x...x." },
    Loop { item: bed("beds/pulse-bed", "Pulse", "drive energy technology"), beats_per_minute: 120.0, pad: 0.25, pluck: 0.3, bass: 0.8,
        chords: [[45, 57, 60, 64], [45, 57, 60, 64], [41, 57, 60, 65], [43, 55, 59, 62]], kick: "x...x...x...x...", snare: REST, hat: "..x...x...x...x." },
    Loop { item: bed("beds/drive-bed", "Night drive", "retro car synth"), beats_per_minute: 100.0, pad: 0.6, pluck: 0.35, bass: 0.8,
        chords: [[40, 59, 64, 67], [36, 60, 64, 67], [43, 59, 62, 67], [38, 57, 62, 66]], kick: "x.......x.......", snare: "....x.......x...", hat: "x.x.x.x.x.x.x.x." },
    Loop { item: bed("beds/focus-bed", "Focus", "work study tutorial"), beats_per_minute: 90.0, pad: 0.5, pluck: 0.5, bass: 0.3,
        chords: [[43, 59, 62, 66], [40, 59, 62, 67], [45, 60, 64, 67], [38, 60, 62, 66]], kick: "x.........x.....", snare: REST, hat: "....x.......x..." },
    Loop { item: bed("beds/lofi-bed", "Laid back", "lofi chill evening"), beats_per_minute: 78.0, pad: 0.7, pluck: 0.25, bass: 0.6,
        chords: [[38, 60, 65, 69], [43, 59, 65, 69], [36, 59, 64, 67], [45, 60, 64, 67]], kick: "x......x..x.....", snare: "....x.......x...", hat: "x.x.x.x.x.x.x.xx" },
    Loop { item: bed("beds/uplift-bed", "Uplift", "hope brand start"), beats_per_minute: 116.0, pad: 0.7, pluck: 0.6, bass: 0.6,
        chords: [[41, 60, 65, 69], [48, 60, 64, 67], [43, 59, 62, 67], [45, 60, 64, 69]], kick: "x...x...x...x...", snare: "....x.......x...", hat: REST },
    Loop { item: bed("beds/playful-bed", "Playful", "children funny animals"), beats_per_minute: 126.0, pad: 0.0, pluck: 1.0, bass: 0.6,
        chords: [[48, 60, 64, 67], [41, 60, 65, 69], [48, 60, 64, 67], [43, 59, 62, 67]], kick: "x.......x.......", snare: "....x.......x.x.", hat: REST },
    Loop { item: bed("beds/tension-bed", "Suspense", "thriller dark waiting"), beats_per_minute: 84.0, pad: 0.9, pluck: 0.2, bass: 0.7,
        chords: [[33, 52, 57, 60], [33, 53, 57, 60], [33, 52, 56, 59], [33, 50, 56, 59]], kick: "x..x............", snare: REST, hat: REST },
    Loop { item: bed("beds/wide-bed", "Wide open", "cinematic landscape drone"), beats_per_minute: 66.0, pad: 1.0, pluck: 0.15, bass: 0.6,
        chords: [[38, 57, 62, 66], [35, 59, 62, 66], [43, 59, 62, 67], [45, 57, 61, 64]], kick: "x...............", snare: REST, hat: REST },
];

/// Everything there is, effects first.
pub fn items() -> impl Iterator<Item = &'static Item> {
    let effects = EFFECTS.iter().map(|effect| &effect.item);
    effects.chain(LOOPS.iter().map(|music| &music.item))
}

/// Makes the sound: stereo, 48 kHz. `None`: there is no such key.
pub fn render(key: &str) -> Option<Result<Audio>> {
    if let Some(effect) = EFFECTS.iter().find(|effect| effect.item.key == key) {
        return Some(played(effect));
    }
    let music = LOOPS.iter().find(|music| music.item.key == key)?;
    Some(looped(music))
}

/// A PCM WAV file of 16 bits.
pub fn wav(audio: &Audio) -> Vec<u8> {
    let bytes = u32::try_from(audio.samples().len() * 2).unwrap_or(u32::MAX);
    let (rate, channels) = (audio.sample_rate(), audio.channels());
    let mut out = Vec::with_capacity(44 + audio.samples().len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&bytes.saturating_add(36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for sample in audio.samples() {
        let whole = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&whole.to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------- making them

/// The same noise every time.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 as f64 / u64::MAX as f64) * 2.0 - 1.0
    }
}

/// A band-pass whose middle may move with every sample.
#[derive(Default)]
struct Band {
    first: f64,
    second: f64,
}

impl Band {
    fn step(&mut self, x: f64, hz: f64, q: f64) -> f64 {
        let g = (PI * hz.clamp(20.0, 0.45 * f64::from(RATE)) / f64::from(RATE)).tan();
        let a = 1.0 / (1.0 + g * (g + 1.0 / q));
        let v = x - self.second;
        let band = a * self.first + g * a * v;
        let low = self.second + g * band;
        self.first = 2.0 * band - self.first;
        self.second = 2.0 * low - self.second;
        band / q
    }
}

fn wave(kind: Wave, phase: f64) -> f64 {
    let turn = phase.fract();
    match kind {
        Wave::Sine => (phase * TAU).sin(),
        Wave::Triangle => 1.0 - 4.0 * (turn - 0.5).abs(),
        Wave::Saw => 2.0 * turn - 1.0,
        Wave::Bell => {
            let partial = |ratio: f64, gain: f64| (phase * ratio * TAU).sin() * gain;
            partial(1.0, 1.0) + partial(2.76, 0.32) + partial(5.4, 0.12)
        }
        Wave::Noise => 0.0,
    }
}

/// On its way from the first to the second: evenly, or quickly at first.
fn between([from, to]: [f64; 2], t: f64, length: f64, glide: f64) -> f64 {
    let done = if glide > 0.0 {
        1.0 - (-t / glide).exp()
    } else {
        t / length
    };
    // Pitch is heard in ratios.
    if from > 0.0 && to > 0.0 {
        from * (to / from).powf(done)
    } else {
        from + (to - from) * done
    }
}

fn gains(pan: f64) -> [f64; 2] {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
    [angle.cos(), angle.sin()]
}

fn sing(voice: &Voice, seed: u64, out: &mut [[f64; 2]]) {
    let rate = f64::from(RATE);
    let mut noise = Noise(0x9E37_79B9_7F4A_7C15 ^ (seed + 1).wrapping_mul(0x2545_F491_4F6C_DD1D));
    let mut band = Band::default();
    let mut phase = 0.0;
    let start = (voice.at * rate) as usize;
    let count = (voice.length * rate) as usize;
    for (n, slot) in out.iter_mut().skip(start).take(count).enumerate() {
        let t = n as f64 / rate;
        let left = voice.length - t;
        phase += between(voice.hz, t, voice.length, voice.glide) / rate;
        let raw = match voice.wave {
            Wave::Noise => noise.next(),
            kind => wave(kind, phase),
        };
        let heard = match voice.band {
            Some(hz) => band.step(raw, between(hz, t, voice.length, voice.glide), voice.q),
            None => raw,
        };
        let rise = (t / voice.attack).min(1.0);
        let rise = rise * rise * (3.0 - 2.0 * rise);
        let fall = if voice.decay > 0.0 {
            (-(t - voice.attack).max(0.0) / voice.decay).exp()
        } else {
            1.0
        };
        // No click at the end, however much is left of it.
        let end = (left / 0.004).min(1.0);
        let value = heard * rise * fall * end * voice.gain;
        let travelled = t / voice.length;
        let pan = voice.pan[0] + (voice.pan[1] - voice.pan[0]) * travelled;
        let [l, r] = gains(pan);
        slot[0] += value * l;
        slot[1] += value * r;
    }
}

/// A few echoes in each ear, close enough together to be one room.
fn room(out: &mut Vec<[f64; 2]>, amount: f64) {
    if amount <= 0.0 {
        return;
    }
    const ECHOES: [([usize; 2], f64); 4] = [
        ([1553, 1747], 0.55),
        ([2269, 2473], 0.42),
        ([3323, 3067], 0.32),
        ([4441, 4783], 0.24),
    ];
    let tail = (f64::from(RATE) * (0.15 + 0.9 * amount)) as usize;
    let dry = out.clone();
    out.resize(dry.len() + tail, [0.0; 2]);
    let mut wet = vec![[0.0_f64; 2]; out.len()];
    for (delays, gain) in ECHOES {
        let feedback = 0.35 + 0.4 * amount;
        let mut comb = vec![[0.0_f64; 2]; out.len()];
        for n in 0..out.len() {
            for ear in 0..2 {
                let Some(before) = n.checked_sub(delays[ear]) else {
                    continue;
                };
                let direct = dry.get(before).map_or(0.0, |sample| sample[ear]);
                comb[n][ear] = direct + comb[before][ear] * feedback;
                wet[n][ear] += comb[n][ear] * gain;
            }
        }
    }
    let count = out.len();
    for (n, (slot, wet)) in out.iter_mut().zip(wet).enumerate() {
        let fade = ((count - n) as f64 / tail as f64).min(1.0);
        for ear in 0..2 {
            slot[ear] = (slot[ear] + wet[ear] * amount) * if n < dry.len() { 1.0 } else { fade };
        }
    }
}

/// Brings `sound` to the loudness of the library.
fn level(sound: &[[f64; 2]], whole: bool) -> Result<Audio> {
    let samples =
        |gain: f64| -> Vec<f32> { sound.iter().flatten().map(|s| (s * gain) as f32).collect() };
    let peak = sound
        .iter()
        .flatten()
        .fold(1e-9_f64, |max, s| max.max(s.abs()));
    let unit = 1.0 / peak;
    // The shortest time that has a loudness is 400 ms.
    let mut padded = samples(unit);
    let shortest = RATE as usize; // half a second in two channels
    if padded.len() < shortest {
        padded.resize(shortest, 0.0);
    }
    let report = measure(&Audio::from_interleaved(RATE, 2, padded)?)?;
    let loudness = if whole {
        report.integrated_lufs
    } else {
        report.max_momentary_lufs
    };
    let wanted = loudness.map_or(0.0, |loudness| LUFS - loudness);
    let gain = wanted.min(PEAK_DB - report.true_peak_dbtp);
    Ok(Audio::from_interleaved(
        RATE,
        2,
        samples(unit * 10.0_f64.powf(gain / 20.0)),
    )?)
}

fn played(effect: &Effect) -> Result<Audio> {
    let ends = effect.voices.iter().map(|voice| voice.at + voice.length);
    let seconds = ends.fold(0.0, f64::max);
    let mut out = vec![[0.0; 2]; (seconds * f64::from(RATE)) as usize];
    for (n, voice) in effect.voices.iter().enumerate() {
        sing(voice, n as u64, &mut out);
    }
    room(&mut out, effect.room);
    level(&out, false)
}

fn hertz(note: u8) -> f64 {
    440.0 * 2.0_f64.powf((f64::from(note) - 69.0) / 12.0)
}

fn looped(music: &Loop) -> Result<Audio> {
    let rate = f64::from(RATE);
    let bar = 240.0 / music.beats_per_minute;
    let count = (bar * 4.0 * rate).round() as usize;
    let mut out = vec![[0.0; 2]; count];
    let mut scratch = Vec::new();
    let mut seed = 0;
    let mut note = |voice: Voice, begins: f64| {
        seed += 1;
        scratch.clear();
        scratch.resize((voice.length * rate) as usize, [0.0; 2]);
        sing(&voice, seed, &mut scratch);
        let first = (begins * rate) as usize;
        for (n, sample) in scratch.iter().enumerate() {
            // What reaches over the end belongs to the beginning.
            let slot = &mut out[(first + n) % count];
            slot[0] += sample[0];
            slot[1] += sample[1];
        }
    };
    for (index, chord) in music.chords.iter().enumerate() {
        let begins = index as f64 * bar;
        let steady = |hz: f64| [hz, hz];
        let bass = hertz(chord[0]);
        if music.bass > 0.0 {
            for beat in [0.0, 2.0] {
                let voice = Voice {
                    wave: Wave::Triangle,
                    hz: steady(bass),
                    length: bar * 0.55,
                    attack: 0.01,
                    decay: bar * 0.3,
                    gain: 0.5 * music.bass,
                    ..V
                };
                note(voice, begins + beat * bar / 4.0);
            }
        }
        if music.pad > 0.0 {
            for (n, tone) in chord.iter().enumerate() {
                // Two that are a little apart beat slowly, which makes it wide.
                for (detune, pan) in [(0.997, -0.6), (1.003, 0.6)] {
                    let voice = Voice {
                        wave: Wave::Triangle,
                        hz: steady(hertz(*tone) * detune),
                        length: bar * 1.5,
                        attack: bar * 0.35,
                        decay: bar * 0.45,
                        gain: 0.13 * music.pad / (1.0 + n as f64 * 0.25),
                        pan: [pan, pan],
                        ..V
                    };
                    note(voice, begins);
                }
            }
        }
        if music.pluck > 0.0 {
            for step in 0..8 {
                let tone = chord[1 + [0, 1, 2, 1, 0, 2, 1, 2][step]];
                let pan = if step % 2 == 0 { -0.35 } else { 0.35 };
                let voice = Voice {
                    wave: Wave::Triangle,
                    hz: steady(hertz(tone + 12)),
                    length: 0.7,
                    attack: 0.003,
                    decay: 0.14,
                    gain: 0.3 * music.pluck,
                    pan: [pan, pan],
                    ..V
                };
                note(voice, begins + step as f64 * bar / 8.0);
            }
        }
        for step in 0..16 {
            let at = begins + step as f64 * bar / 16.0;
            let struck = |pattern: &str| pattern.as_bytes().get(step) == Some(&b'x');
            if struck(music.kick) {
                let hz = [130.0, 44.0];
                note(
                    Voice {
                        hz,
                        glide: 0.03,
                        length: 0.3,
                        attack: 0.001,
                        decay: 0.07,
                        gain: 0.8,
                        ..V
                    },
                    at,
                );
            }
            if struck(music.snare) {
                let band = Some([1900.0, 1500.0]);
                note(
                    Voice {
                        band,
                        length: 0.2,
                        attack: 0.001,
                        decay: 0.045,
                        gain: 0.45,
                        ..N
                    },
                    at,
                );
            }
            if struck(music.hat) {
                let band = Some([9000.0, 9000.0]);
                note(
                    Voice {
                        band,
                        length: 0.07,
                        attack: 0.0005,
                        decay: 0.015,
                        gain: 0.16,
                        ..N
                    },
                    at,
                );
            }
        }
    }
    level(&out, true)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn made() -> Vec<(&'static Item, Audio)> {
        let make = |item: &'static Item| (item, render(item.key).unwrap().unwrap());
        items().map(make).collect()
    }

    #[test]
    fn every_sound_is_whole_and_as_loud_as_the_others() {
        for (item, audio) in made() {
            let samples = audio.samples();
            assert!(samples.iter().all(|s| s.is_finite()), "{}", item.key);
            let mut padded = samples.to_vec();
            padded.resize(padded.len().max(RATE as usize), 0.0);
            let report = measure(&Audio::from_interleaved(RATE, 2, padded).unwrap()).unwrap();
            let peak = report.true_peak_dbtp;
            assert!(peak <= PEAK_DB + 0.1, "{}: {peak} dB", item.key);
            let loudness = if item.loops {
                report.integrated_lufs
            } else {
                report.max_momentary_lufs
            };
            let off = loudness.unwrap() - LUFS;
            // A short click cannot be that loud without being cut off.
            let short = peak > PEAK_DB - 0.2 && (-14.0..0.2).contains(&off);
            assert!(off.abs() < 0.2 || short, "{}: {off} LU", item.key);
            let seconds = samples.len() as f64 / f64::from(RATE) / 2.0;
            let range = if item.loops { 6.0..16.0 } else { 0.02..3.0 };
            assert!(range.contains(&seconds), "{}: {seconds} s", item.key);
        }
    }

    #[test]
    fn effects_end_quietly_and_loops_go_on_without_a_seam() {
        for (item, audio) in made() {
            let samples = audio.samples();
            let steps = samples.windows(3).map(|w| (w[2] - w[0]).abs());
            let largest = steps.fold(0.0_f32, f32::max);
            let seam = if item.loops {
                (samples[0] - samples[samples.len() - 2]).abs()
            } else {
                samples[samples.len() - 2..]
                    .iter()
                    .fold(0.0, |max, s| s.abs().max(max))
            };
            let allowed = if item.loops { largest } else { 0.02 };
            assert!(seam <= allowed, "{}: {seam} over {allowed}", item.key);
        }
    }

    #[test]
    fn the_list_has_no_doubles_and_no_sound_is_another_one() {
        let keys: BTreeSet<&str> = items().map(|item| item.key).collect();
        let names: BTreeSet<&str> = items().map(|item| item.name).collect();
        assert_eq!(
            (keys.len(), names.len()),
            (items().count(), items().count())
        );
        let loops = items().filter(|item| item.loops).count();
        assert!(keys.len() - loops >= 40 && loops >= 12);
        let sounds: BTreeSet<Vec<u8>> = made().iter().map(|(_, audio)| wav(audio)).collect();
        assert_eq!(sounds.len(), keys.len());
        assert!(render("sfx/nothing").is_none());
    }

    #[test]
    fn a_wav_file_says_what_it_holds() {
        let audio = render("sfx/tap").unwrap().unwrap();
        let file = wav(&audio);
        assert_eq!((&file[..4], &file[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        assert_eq!(number(24), RATE);
        assert_eq!(number(40) as usize, audio.samples().len() * 2);
        assert_eq!(file.len(), 44 + audio.samples().len() * 2);
    }
}
