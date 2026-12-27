#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What a model is given of a design, and what becomes of its answer.

use std::path::{Path, PathBuf};

use reframe_core::graphic::{Node, NodeKind};
use reframe_core::{Id, Made};
use reframe_frame::Frame;
use reframe_media::{ImageSource, encode_png};
use reframe_session::audio_engine::silent_factory;
use reframe_session::remake::{Landing, Site, Source, Want};
use reframe_session::state::EditorState;
use serde_json::{Value, json};

const W: u32 = 600;
const H: u32 = 400;
const RED: [u8; 4] = [240, 20, 20, 255];

/// Every pixel has its own colour, so that one that moved is noticed.
fn picture() -> Frame {
    let mut frame = Frame::filled(W, H, [0, 0, 90, 255]).unwrap();
    for y in 0..H {
        for x in 0..W {
            frame.set_pixel(x, y, [(x % 256) as u8, (y % 256) as u8, 90, 255]);
        }
    }
    frame
}

struct Desk {
    state: EditorState,
    dir: tempfile::TempDir,
    clip: Id,
    layer: Id,
}

fn must(state: &mut EditorState, name: &str, args: &Value) {
    let result: Value = serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap();
    assert_eq!(result["ok"], true, "{name} {args}: {result}");
}

/// A design of one picture, 600 by 400.
fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Old.png");
    std::fs::write(&file, encode_png(&picture()).unwrap()).unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().join("config")));
    let args = json!({ "kind": "photo", "photo": file, "folder": dir.path().join("project") });
    must(&mut state, "new_project", &args);
    let still = &state.project().stills[0];
    let (clip, layer) = (still.clip.id, still.graphic().unwrap().nodes[0].id);
    must(&mut state, "open_graphic", &json!({}));
    Desk {
        state,
        dir,
        clip,
        layer,
    }
}

fn made() -> Made {
    Made {
        by: "Somebody".into(),
        model: "One".into(),
        prompt: "A boat".into(),
        at: 1,
        terms: String::new(),
        how: None,
    }
}

impl Desk {
    fn node(&self) -> &Node {
        let still = self.state.project().still_of(self.clip).unwrap();
        still.graphic().unwrap().node(self.layer).unwrap()
    }

    fn site(&self, more: Value) -> Site {
        let mut site = json!({ "clip": self.clip, "layer": self.layer });
        let more = more.as_object().unwrap().clone();
        site.as_object_mut().unwrap().extend(more);
        serde_json::from_value(site).unwrap()
    }

    fn change(&mut self, changes: Value) {
        let op = reframe_core::Operation::UpdateNode {
            clip: self.clip,
            node: self.layer,
            changes: changes.as_object().unwrap().clone(),
        };
        self.state.apply(op).unwrap();
    }

    fn land(&mut self, answer: &Frame, landing: &Landing) -> reframe_session::remake::Landed {
        let file = self.dir.path().join("answer.png");
        std::fs::write(&file, encode_png(answer).unwrap()).unwrap();
        let files = [(file, [answer.width(), answer.height()])];
        self.state.land(&files, &made(), landing, true).unwrap()
    }

    fn file(&self, asset: Id) -> PathBuf {
        let root: &Path = self.state.folder().unwrap();
        root.join(&self.state.project().asset(asset).unwrap().path)
    }

    fn shown(&self) -> Frame {
        let NodeKind::Image { asset, .. } = self.node().kind else {
            panic!("no picture");
        };
        open(&self.file(asset))
    }

    /// Fills what `source` asks for with red, a bit larger than it was asked for.
    fn painted(&mut self, source: &Source) -> Frame {
        let material = source.read().unwrap();
        let sent = material.picture.as_ref().unwrap();
        let answer = Frame::filled(sent.width() * 2, sent.height() * 2, RED).unwrap();
        material.put_back(&answer).unwrap()
    }
}

fn open(file: &Path) -> Frame {
    let source = ImageSource::open(file).unwrap();
    Frame::clone(source.frame_at(reframe_core::Ticks::ZERO))
}

#[test]
fn only_what_was_marked_changes() {
    let mut desk = desk();
    let before = desk.node().clone();
    let site = desk.site(json!({ "area": [[200, 100], [300, 100], [300, 180], [200, 180]] }));
    let source = desk.state.source(Want::Fill, &site).unwrap();
    let material = source.read().unwrap();
    let (sent, mask) = (
        material.picture.clone().unwrap(),
        material.mask.clone().unwrap(),
    );
    // What is around it goes along, and no more.
    assert_eq!((sent.width(), sent.height()), (228, 208));
    assert_eq!((mask.width(), mask.height()), (228, 208));
    assert_eq!(sent.pixel(0, 0), Some([200 - 64, 100 - 64, 90, 255]));
    assert_eq!(mask.pixel(10, 10), Some([0, 0, 0, 255]));
    assert_eq!(mask.pixel(114, 104), Some([255; 4]));

    let answer = desk.painted(&source);
    let landed = desk.land(&answer, &source.landing);
    assert_eq!(
        (landed.instead, landed.layers.as_slice()),
        (None, &[desk.layer][..])
    );
    let (old, new) = (picture(), desk.shown());
    for y in 0..H {
        for x in 0..W {
            let inside = (199..=300).contains(&x) && (99..=180).contains(&y);
            assert!(inside || new.pixel(x, y) == old.pixel(x, y), "{x} {y}");
        }
    }
    assert_eq!(new.pixel(250, 140), Some(RED));
    let edge = new.pixel(203, 140).unwrap();
    assert!(edge[0] < 240 && edge[0] > 203, "{edge:?} has a soft edge");
    // All else of the layer is as before, and one step back brings the picture back.
    let mut after = desk.node().clone();
    after.kind = before.kind.clone();
    assert_eq!(after, before);
    assert!(desk.state.undo().unwrap());
    assert_eq!(desk.node(), &before);
}

#[test]
fn a_part_is_found_in_a_picture_that_is_turned_and_cropped() {
    let mut desk = desk();
    // A quarter turn, and the lower half of that: what is seen are the 300 columns on the left.
    desk.change(json!({ "photo": { "turns": 1, "crop": { "top": 0.5 } },
        "x": 50, "y": 20, "width": 400, "height": 300 }));
    let site = desk.site(json!({ "area": [[50, 20], [60, 20], [60, 30], [50, 30]] }));
    let source = desk.state.source(Want::Fill, &site).unwrap();
    let old = picture();
    let new = desk.painted(&source);
    let changed = |x: u32, y: u32| new.pixel(x, y) != old.pixel(x, y);
    // The upper left corner of the box is the lower edge of the file, in its middle.
    assert!(changed(305, 395), "not where it was marked");
    let count = (0..W * H).filter(|at| changed(at % W, at / W)).count();
    assert!((90..=140).contains(&count), "{count}");

    let hidden = desk.site(json!({ "area": [[600, 20], [620, 20], [620, 60]] }));
    assert!(desk.state.source(Want::Fill, &hidden).is_err());
}

#[test]
fn only_what_is_seen_of_a_picture_is_given_away() {
    let mut desk = desk();
    desk.change(json!({ "photo": { "crop": { "left": 0.5 } }, "width": 300, "height": 400 }));
    let source = desk
        .state
        .source(Want::Change, &desk.site(json!({})))
        .unwrap();
    let sent = source.read().unwrap().picture.unwrap();
    assert_eq!((sent.width(), sent.height()), (300, 400));
    assert_eq!(sent.pixel(0, 0), Some([300_u32 as u8, 0, 90, 255]));
    let new = desk.painted(&source);
    assert_eq!(
        (new.pixel(299, 5), new.pixel(300, 5)),
        (picture().pixel(299, 5), Some(RED))
    );
}

#[test]
fn what_is_added_at_an_edge_leaves_the_picture_where_it_is() {
    let mut desk = desk();
    desk.change(json!({ "width": 300, "height": 200, "x": 100, "y": 100 }));
    let site = desk.site(json!({ "extend": [50, 0, 0, 25] }));
    let source = desk.state.source(Want::Extend, &site).unwrap();
    let new = desk.painted(&source);
    // Two pixels for each unit.
    assert_eq!((new.width(), new.height()), (W + 100, H + 50));
    let old = picture();
    for (x, y) in [(0, 0), (599, 399), (300, 200)] {
        assert_eq!(new.pixel(x + 100, y), old.pixel(x, y));
    }
    assert_eq!(
        (new.pixel(20, 20), new.pixel(400, 440)),
        (Some(RED), Some(RED))
    );
    let landing = source.landing.clone();
    desk.land(&new, &landing);
    let node = desk.node();
    let place = (node.x, node.y, node.width, node.height);
    assert_eq!(place, (50.0, 100.0, Some(350.0), Some(225.0)));
    let crop = &node.photo.clone().unwrap_or_default().crop;
    assert!(
        [crop.left, crop.top, crop.right, crop.bottom]
            .iter()
            .all(|v| v.abs() < 1e-9)
    );

    // A crop that hides enough of the picture needs no model.
    desk.change(json!({ "photo": { "crop": { "right": 0.5 } }, "width": 175 }));
    let site = desk.site(json!({ "extend": [0, 0, 20, 0] }));
    let error = desk.state.source(Want::Extend, &site).unwrap_err();
    assert!(error.to_string().contains("crop"), "{error}");
}

#[test]
fn an_answer_that_comes_too_late_is_kept_in_the_media() {
    let mut desk = desk();
    let source = desk
        .state
        .source(Want::Change, &desk.site(json!({})))
        .unwrap();
    let answer = desk.painted(&source);
    let gone = reframe_core::Operation::DeleteNode {
        clip: desk.clip,
        node: desk.layer,
    };
    desk.state.apply(gone).unwrap();
    let landed = desk.land(&answer, &source.landing);
    assert_eq!(landed.instead, Some("the layer is gone"));
    let asset = desk.state.project().asset(landed.assets[0]).unwrap();
    assert_eq!(asset.made, Some(made()));
}

#[test]
fn a_new_picture_and_a_picture_in_parts_become_layers() {
    let mut desk = desk();
    let site: Site = serde_json::from_value(json!({
        "clip": desk.clip, "frame": [100, 100, 200, 200], "name": "Boat",
    }))
    .unwrap();
    let source = desk.state.source(Want::New, &site).unwrap();
    let landed = desk.land(&Frame::filled(100, 50, RED).unwrap(), &source.landing);
    let still = desk.state.project().still_of(desk.clip).unwrap();
    let node = still.graphic().unwrap().node(landed.layers[0]).unwrap();
    assert_eq!((node.name.as_str(), node.by_agent), ("Boat", true));
    let place = (node.x, node.y, node.width, node.height);
    assert_eq!(place, (100.0, 150.0, Some(200.0), Some(100.0)));

    let source = desk
        .state
        .source(Want::Split, &desk.site(json!({})))
        .unwrap();
    let files: Vec<_> = [10, 20, 30]
        .map(|tone| {
            let file = desk.dir.path().join(format!("{tone}.png"));
            let frame = Frame::filled(W, H, [tone, 0, 0, 100]).unwrap();
            std::fs::write(&file, encode_png(&frame).unwrap()).unwrap();
            (file, [W, H])
        })
        .into();
    let landed = desk
        .state
        .land(&files, &made(), &source.landing, false)
        .unwrap();
    assert_eq!((landed.assets.len(), landed.layers.len()), (3, 3));
    let still = desk.state.project().still_of(desk.clip).unwrap();
    let order: Vec<Id> = still
        .graphic()
        .unwrap()
        .nodes
        .iter()
        .map(|node| node.id)
        .collect();
    assert_eq!(order[1..4], landed.layers[..], "right above the old one");
    assert!(desk.node().hidden);
}

#[test]
fn a_cutout_keeps_its_outline_when_it_is_changed() {
    let mut desk = desk();
    let mut thing = Frame::filled(100, 100, [0; 4]).unwrap();
    for at in 0..50 * 100 {
        thing.set_pixel(at % 100, at / 100, [9, 200, 9, 255]);
    }
    let site: Site = serde_json::from_value(json!({ "clip": desk.clip })).unwrap();
    let source = desk.state.source(Want::New, &site).unwrap();
    let landed = desk.land(&thing, &source.landing);
    let site = json!({ "clip": desk.clip, "layer": landed.layers[0] });
    let site: Site = serde_json::from_value(site).unwrap();
    for want in [Want::Change, Want::Enlarge] {
        let material = desk.state.source(want, &site).unwrap().read().unwrap();
        let answer = Frame::filled(200, 200, RED).unwrap();
        let new = match want {
            Want::Enlarge => material.enlarged(&answer, 2).unwrap(),
            _ => material.put_back(&answer).unwrap(),
        };
        let below = new.pixel(10, new.height() - 5).unwrap();
        assert_eq!((new.pixel(10, 10), below[3]), (Some(RED), 0), "{want:?}");
    }
}

fn how(source: &Source, task: &str, group: u64) -> Made {
    Made {
        how: Some(Box::new(source.how(task, [W, H], group))),
        ..made()
    }
}

impl Desk {
    /// Answers with one picture of each colour, all to the same wish.
    fn answered(&mut self, want: Want, task: &str, site: Value, tones: &[u8]) {
        let source = self.state.source(want, &self.site(site)).unwrap();
        let material = source.read().unwrap();
        let sent = material.picture.as_ref().unwrap();
        let files = tones.iter().map(|tone| {
            let answer = Frame::filled(sent.width(), sent.height(), [*tone, 0, 0, 255]).unwrap();
            let answer = material.put_back(&answer).unwrap();
            let file = self.dir.path().join(format!("{task}-{tone}.png"));
            std::fs::write(&file, encode_png(&answer).unwrap()).unwrap();
            (file, [answer.width(), answer.height()])
        });
        let files: Vec<_> = files.collect();
        let group = self.state.project().next_id();
        let made = how(&source, task, group);
        self.state
            .land(&files, &made, &source.landing, false)
            .unwrap();
    }

    fn remake(&self) -> reframe_session::remake::RemakeJson {
        let graphic = self.state.inspector_snapshot().graphic.unwrap();
        graphic.remake.unwrap()
    }

    /// The assets that can be chosen, and which is shown.
    fn choice(&self) -> (Vec<u64>, usize) {
        let results = self.remake().results;
        let shown = results.iter().position(|own| own.shown).unwrap_or(99);
        (results.iter().map(|own| own.asset).collect(), shown)
    }

    fn show(&mut self, asset: u64) {
        let args = json!({ "node": self.layer, "asset": asset });
        must(&mut self.state, "show_result", &args);
    }

    fn select(&mut self) {
        let args = json!({ "nodes": [self.layer] });
        must(&mut self.state, "select_nodes", &args);
    }
}

#[test]
fn one_of_several_answers_is_taken_in_one_step() {
    let mut desk = desk();
    desk.select();
    let before = desk.node().clone();
    desk.answered(Want::Change, "change", json!({}), &[50, 100, 150]);
    let (results, shown) = desk.choice();
    // The original and three answers, the first of which is there.
    assert_eq!((results.len(), shown), (4, 1));
    assert!(desk.remake().results[0].original);
    desk.show(results[3]);
    assert_eq!(desk.shown().pixel(9, 9), Some([150, 0, 0, 255]));
    desk.show(results[2]);
    assert_eq!(desk.choice(), (results.clone(), 2));
    assert!(desk.state.undo().unwrap());
    assert_eq!(desk.node(), &before, "one step brings all of it back");
    assert!(desk.state.redo().unwrap());
    assert_eq!(desk.choice().1, 2);

    // After a restart the way back is still there.
    let folder = desk.state.folder().unwrap().to_path_buf();
    must(&mut desk.state, "save_project", &json!({}));
    desk.state = EditorState::with_audio(silent_factory());
    desk.state
        .set_config_dir(Some(desk.dir.path().join("config")));
    desk.state.open_project(&folder, true).unwrap();
    must(&mut desk.state, "open_graphic", &json!({}));
    desk.select();
    assert_eq!(desk.choice(), (results.clone(), 2));
    desk.show(results[0]);
    assert_eq!(desk.node().kind, before.kind);
    assert_eq!(
        desk.choice(),
        (results, 0),
        "the answers stay with the original"
    );
}

#[test]
fn an_extended_picture_goes_back_to_its_old_frame() {
    let mut desk = desk();
    desk.change(json!({ "width": 300, "height": 200, "x": 100, "y": 100 }));
    desk.select();
    let place = |desk: &Desk| {
        let node = desk.node();
        (node.x, node.y, node.width.unwrap(), node.height.unwrap())
    };
    let sides = json!({ "extend": [50, 0, 0, 25] });
    desk.answered(Want::Extend, "extend", sides, &[50, 100]);
    assert_eq!(place(&desk), (50.0, 100.0, 350.0, 225.0));
    // Another change on top of it.
    desk.answered(Want::Change, "change", json!({}), &[200]);
    let results = desk.choice().0;
    assert_eq!(results.len(), 3, "the original, the one before, and this");
    desk.show(results[0]);
    let (x, y, w, h) = place(&desk);
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    assert!(
        near(x, 100.0) && near(y, 100.0) && near(w, 300.0) && near(h, 200.0),
        "{x} {y} {w} {h}"
    );
    let crop = desk.node().photo.clone().unwrap_or_default().crop;
    assert!(
        [crop.left, crop.top, crop.right, crop.bottom]
            .iter()
            .all(|v| v.abs() < 1e-3)
    );
    assert_eq!(desk.shown().pixel(7, 9), picture().pixel(7, 9));
    // And forward again.
    let results = desk.choice().0;
    desk.show(results[1]);
    let (x, _, w, h) = place(&desk);
    assert!(
        near(x, 50.0) && near(w, 350.0) && near(h, 225.0),
        "{x} {w} {h}"
    );
}

#[test]
fn again_begins_with_the_picture_from_before() {
    let mut desk = desk();
    desk.select();
    must(&mut desk.state, "open_mark", &json!({}));
    let args = json!({ "with": "frame", "points": [[200, 100], [300, 180]] });
    must(&mut desk.state, "mark", &args);
    desk.answered(Want::Fill, "fill", json!({ "marked": true }), &[50]);
    let source = desk
        .state
        .source(Want::Fill, &desk.site(json!({ "again": true })));
    let source = source.unwrap();
    let sent = source.read().unwrap();
    // The old picture and the same part, not what was made of it.
    let middle = sent.picture.as_ref().unwrap().pixel(114, 104).unwrap();
    assert_ne!(middle, [50, 0, 0, 255]);
    assert_eq!(sent.mask.unwrap().pixel(114, 104), Some([255; 4]));
    desk.answered(Want::Fill, "fill", json!({ "again": true }), &[90]);
    assert_eq!(
        desk.choice().0.len(),
        3,
        "both answers are beside the original"
    );
    let new = desk
        .state
        .source(Want::Fill, &desk.site(json!({ "marked": true })));
    assert!(new.is_err(), "the mark is gone with the picture it was on");
}

#[test]
fn a_part_is_marked_by_a_frame_a_line_and_a_brush() {
    let mut desk = desk();
    desk.select();
    must(&mut desk.state, "open_mark", &json!({}));
    let wish = |desk: &Desk| {
        desk.state
            .source(Want::Fill, &desk.site(json!({ "marked": true })))
    };
    assert!(wish(&desk).is_err(), "nothing is marked yet");
    for args in [
        json!({ "with": "frame", "points": [[100, 100], [200, 200]] }),
        json!({ "with": "line", "points": [[100, 100], [150, 100], [150, 150]], "erase": true }),
        json!({ "with": "brush", "points": [[400, 300]], "size": 40 }),
    ] {
        must(&mut desk.state, "mark", &args);
    }
    let shown = desk
        .state
        .inspector_snapshot()
        .graphic
        .unwrap()
        .mark
        .unwrap();
    assert_eq!(shown.strokes.len(), 3);
    assert_eq!(shown.strokes[2].size, 40.0);
    let source = wish(&desk).unwrap();
    let new = desk.painted(&source);
    let old = picture();
    let changed = |x, y| new.pixel(x, y) != old.pixel(x, y);
    assert!(changed(120, 180) && changed(400, 300) && changed(412, 300));
    assert!(!changed(145, 110) && !changed(430, 300) && !changed(300, 250));
    must(&mut desk.state, "mark_back", &json!({}));
    let new = desk.painted(&wish(&desk).unwrap());
    assert_eq!(new.pixel(400, 300), old.pixel(400, 300));
    must(&mut desk.state, "select_nodes", &json!({ "nodes": [] }));
    assert!(
        desk.state
            .inspector_snapshot()
            .graphic
            .unwrap()
            .mark
            .is_none()
    );
}

#[test]
fn an_empty_box_is_filled_and_can_show_what_is_around_it() {
    let mut desk = desk();
    let args = json!({ "tool": "image", "x": 100, "y": 100, "x2": 200, "y2": 150 });
    must(&mut desk.state, "draw_node", &args);
    let still = desk.state.project().still_of(desk.clip).unwrap();
    desk.layer = still.graphic().unwrap().nodes.last().unwrap().id;
    assert!(desk.remake().empty);
    let source = desk
        .state
        .source(Want::New, &desk.site(json!({ "around": true })))
        .unwrap();
    // As large as a picture should be, in the proportions of the box.
    assert_eq!(source.wanted, Some([1024, 512]));
    assert!(source.has_scene() && source.references() == 1);
    let around = source.read().unwrap().references.remove(0);
    assert_eq!((around.width(), around.height()), (250, 126));
    let landed = desk.land(&Frame::filled(1024, 512, RED).unwrap(), &source.landing);
    assert_eq!(landed.layers, [desk.layer]);
    assert_eq!(desk.shown().pixel(0, 0), Some(RED));
}

#[test]
fn what_nothing_uses_can_be_deleted_and_the_way_back_stays() {
    let mut desk = desk();
    desk.select();
    let count = |desk: &mut Desk| {
        let told = desk.state.invoke_json("unused_results", "{}");
        let told: Value = serde_json::from_str(&told).unwrap();
        (
            told["data"]["count"].clone(),
            told["data"]["bytes"].as_u64().unwrap(),
        )
    };
    assert_eq!(count(&mut desk), (json!(0), 0));
    desk.answered(Want::Change, "change", json!({}), &[50, 100, 150]);
    let first = desk.choice().0[1];
    desk.answered(Want::Change, "change", json!({}), &[200]);
    // The two that were not taken. The first one was changed again and is needed for the way back.
    let (unused, bytes) = count(&mut desk);
    assert_eq!(unused, 2);
    assert!(bytes > 0);
    let left = desk.file(Id(first + 1));
    must(&mut desk.state, "delete_unused_results", &json!({}));
    assert!(!left.exists() && desk.file(Id(first)).exists());
    assert_eq!(count(&mut desk).0, 0);
    let results = desk.choice().0;
    assert_eq!(results.len(), 3);
    desk.show(results[0]);
    assert_eq!(desk.shown().pixel(5, 5), picture().pixel(5, 5));
}
