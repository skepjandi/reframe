//! Pictures that go along: what is shown, what is sent, and what becomes of the answer.

use base64::engine::general_purpose::STANDARD;
use reframe_core::Ticks;
use reframe_core::graphic::NodeKind;
use reframe_media::{ImageSource, encode_png};

use super::*;

const W: u32 = 600;
const H: u32 = 400;
const RED: [u8; 4] = [240, 20, 20, 255];

struct Design {
    state: EditorState,
    folder: tempfile::TempDir,
    clip: Id,
    layer: Id,
}

/// A design of one picture.
fn design() -> Design {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Old.png");
    let mut picture = Frame::filled(W, H, [0, 0, 90, 255]).unwrap();
    for at in 0..W * H {
        let (x, y) = (at % W, at / W);
        picture.set_pixel(x, y, [(x % 256) as u8, (y % 256) as u8, 90, 255]);
    }
    std::fs::write(&file, encode_png(&picture).unwrap()).unwrap();
    let mut state = EditorState::with_audio(reframe_session::audio_engine::silent_factory());
    state.set_config_dir(Some(folder.path().join("config")));
    let args = json!({ "kind": "photo", "photo": file, "folder": folder.path().join("project") });
    let made: Value =
        serde_json::from_str(&state.invoke_json("new_project", &args.to_string())).unwrap();
    assert_eq!(made["ok"], true, "{made}");
    let still = &state.project().stills[0];
    let (clip, layer) = (still.clip.id, still.graphic().unwrap().nodes[0].id);
    Design {
        state,
        folder,
        clip,
        layer,
    }
}

impl Design {
    /// The first picture in the media, which the layer shows at first.
    fn asset(&self) -> Id {
        self.state.project().assets[0].id
    }

    fn wish(&self, more: Value) -> Value {
        let mut wish = json!({ "kind": "picture", "clip": self.clip, "layer": self.layer });
        let more = more.as_object().unwrap().clone();
        wish.as_object_mut().unwrap().extend(more);
        wish
    }

    /// What a layer shows, from its file.
    fn shown(&self, layer: Id) -> Frame {
        let still = self.state.project().still_of(self.clip).unwrap();
        let node = still.graphic().unwrap().node(layer).unwrap();
        let NodeKind::Image { asset, .. } = node.kind else {
            panic!("no picture");
        };
        let file = &self.state.project().asset(asset).unwrap().path;
        let source = ImageSource::open(self.state.folder().unwrap().join(file)).unwrap();
        Frame::clone(source.frame_at(Ticks::ZERO))
    }

    fn ask(
        &mut self,
        works: &Works,
        wishes: Vec<Value>,
        decide: impl FnMut(Approval) -> Answer,
    ) -> Vec<Outcome<String>> {
        let project = self.state.folder().unwrap().to_path_buf();
        ask_and(works, &project, &mut self.state, Mode::Edit, wishes, decide)
    }
}

/// All pictures in a request, as they are.
fn sent(body: &Value) -> Vec<Vec<u8>> {
    let content = body["input"][0]["content"].as_array().unwrap();
    let images = content.iter().filter(|block| block["type"] == "image");
    let data = images.map(|block| block["data"].as_str().unwrap());
    data.map(|data| STANDARD.decode(data).unwrap()).collect()
}

fn answer(pictures: &[Frame]) -> (u16, String) {
    let blocks = pictures.iter().map(|frame| {
        let data = STANDARD.encode(encode_png(frame).unwrap());
        json!({ "type": "image", "mime_type": "image/png", "data": data })
    });
    let blocks: Vec<_> = blocks.collect();
    let steps = json!([{ "type": "model_output", "content": blocks }]);
    (
        200,
        json!({ "status": "completed", "steps": steps }).to_string(),
    )
}

/// Red, as large as what was sent; a red square in nothing when it should be see-through.
fn painted(body: &Value) -> Vec<Frame> {
    let size = sent(body).first().map_or([1024, 1024], |png| {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.png");
        std::fs::write(&file, png).unwrap();
        let source = ImageSource::open(&file).unwrap();
        let frame = source.frame_at(Ticks::ZERO);
        [frame.width(), frame.height()]
    });
    if body["response_format"]["background"] != "transparent" {
        return vec![Frame::filled(size[0], size[1], RED).unwrap()];
    }
    let mut thing = Frame::filled(1024, 1024, [0; 4]).unwrap();
    for at in 0..200 * 100 {
        thing.set_pixel(400 + at % 200, 500 + at / 200, RED);
    }
    vec![thing]
}

fn all(approval: &Approval) -> Vec<Vec<u8>> {
    let files = approval.parts.iter().flat_map(|part| &part.pictures);
    files.map(|file| std::fs::read(file).unwrap()).collect()
}

/// Only the service makes pictures.
fn away(folder: &Path, address: String) -> Works {
    let works = works(folder, false, Some(address));
    let store = works.store.as_ref().unwrap();
    store.remove("flux-2-klein-4b-q4").unwrap();
    works
}

fn ready(folder: &Path, address: String) -> Works {
    let works = away(folder, address);
    works.purse.send_pictures(true).unwrap();
    works
}

const AREA: [[u32; 2]; 4] = [[200, 100], [300, 100], [300, 180], [200, 180]];

#[test]
fn no_picture_leaves_that_was_not_shown() {
    let mut design = design();
    let (clip, like) = (design.clip, design.asset());
    let wishes = vec![
        design.wish(json!({ "task": "fill", "area": AREA })),
        design.wish(json!({ "task": "change", "prompt": "Red", "references": [like] })),
        design.wish(json!({ "task": "enlarge" })),
        design.wish(json!({ "task": "extend", "extend": [60, 0, 0, 0] })),
        design.wish(json!({ "task": "split" })),
        json!({ "kind": "picture", "task": "cutout", "prompt": "A boat", "clip": clip,
            "references": [like], "with": "gemini", "frame": [0, 0, 100, 100], "name": "Boat" }),
    ];
    let (address, asked) = provider_that(wishes.len(), |body| {
        let mut answers = painted(body);
        if body["generation_config"]["thinking_level"] == "high" {
            let [w, h] = [answers[0].width(), answers[0].height()];
            answers = [1, 2, 3]
                .map(|n| Frame::filled(w, h, [n, 0, 0, 255]).unwrap())
                .into();
        }
        answer(&answers)
    });
    let folder = tempfile::tempdir().unwrap();
    let works = ready(folder.path(), address);
    let old = design.shown(design.layer);
    // One after the other, to look at the design in between.
    let mut shown = Vec::new();
    for (at, wish) in wishes.into_iter().enumerate() {
        let results = design.ask(&works, vec![wish], |approval| {
            assert_eq!((approval.may_repeat, approval.parts.len()), (false, 1));
            shown.push(all(&approval));
            Answer::Decision(Decision::Once)
        });
        let told = results[0].as_ref().unwrap();
        assert!(told.contains("in layer"), "{told}");
        let now = design.shown(design.layer);
        match at {
            0 => {
                let inside = |x, y| (199..=300).contains(&x) && (99..=180).contains(&y);
                let kept = |at: u32| {
                    let (x, y) = (at % W, at / W);
                    inside(x, y) || now.pixel(x, y) == old.pixel(x, y)
                };
                assert!(
                    (0..W * H).all(kept),
                    "something outside of the part changed"
                );
                assert_eq!(now.pixel(250, 140), Some(RED));
            }
            1 => assert_eq!(now.pixel(0, 0), Some(RED)),
            2 => assert_eq!((now.width(), now.height()), (2 * W, 2 * H)),
            // Two pixels for each unit now.
            3 => assert_eq!((now.width(), now.height()), (2 * W + 120, 2 * H)),
            _ => {}
        }
    }
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), shown.len());
    for (body, shown) in asked.iter().zip(&shown) {
        assert!(!shown.is_empty());
        assert_eq!(&sent(body), shown, "what is sent is what was shown");
    }
    let still = design.state.project().still_of(clip).unwrap();
    let nodes = &still.graphic().unwrap().nodes;
    // The old one, three parts of it and the boat.
    assert_eq!(nodes.len(), 5);
    let boat = nodes.iter().find(|node| node.name == "Boat").unwrap();
    // Without the empty room around it.
    let ratio = boat.width.unwrap() / boat.height.unwrap();
    assert!((ratio - 204.0 / 104.0).abs() < 0.01, "{ratio}");
    let made = design
        .state
        .project()
        .assets
        .iter()
        .filter_map(|own| own.made.as_ref());
    let tasks: Vec<_> = made
        .map(|made| made.how.as_ref().unwrap().task.clone())
        .collect();
    let wanted = [
        "fill", "change", "enlarge", "extend", "split", "split", "split", "cutout",
    ];
    assert_eq!(tasks, wanted);
    let left = std::fs::read_dir(folder.path().join("generated"))
        .unwrap()
        .count();
    assert_eq!(left, 0, "no copy stays behind");
}

#[test]
fn without_the_users_word_no_picture_can_go() {
    let mut design = design();
    let (address, asked) = provider(Vec::new());
    let folder = tempfile::tempdir().unwrap();
    let works = away(folder.path(), address);
    assert!(!works.purse.sends_pictures(), "it is off at first");
    let like = design.asset();
    let wishes = vec![
        design.wish(json!({ "task": "change", "prompt": "Red", "with": "gemini" })),
        design.wish(json!({ "task": "fill", "area": AREA })),
        json!({ "kind": "picture", "prompt": "x", "with": "gemini", "references": [like] }),
    ];
    let results = design.ask(&works, wishes, |_| panic!("nobody should be asked"));
    assert!(results.iter().all(Result::is_err), "{results:?}");
    assert!(results[0].as_ref().unwrap_err().contains("allow"));
    assert!(asked.lock().unwrap().is_empty());
    let tasks = |works: &Works| spec(works).parameters["properties"]["task"]["enum"].clone();
    assert_eq!(tasks(&works), json!(["new", "cutout"]));
    works.purse.send_pictures(true).unwrap();
    assert!(tasks(&works).as_array().unwrap().contains(&json!("fill")));
    // It is still so after a restart.
    assert!(Purse::load(folder.path()).sends_pictures());
}

#[test]
fn several_are_asked_about_once_and_each_can_be_left_out() {
    let mut design = design();
    let (address, asked) = provider_that(2, |body| answer(&painted(body)));
    let folder = tempfile::tempdir().unwrap();
    let works = ready(folder.path(), address);
    let wish = json!({ "kind": "picture", "with": "gemini", "clip": design.clip, "prompt": "One",
        "size": [300, 200], "more": [{ "prompt": "Two" }, { "prompt": "Three", "size": [100, 100] }] });
    let mut questions = 0;
    let results = design.ask(&works, vec![wish], |approval| {
        questions += 1;
        let words = |part: &reframe_tools::policy::Part| {
            let prompt = part.arguments.iter().find(|(name, _)| name == "prompt");
            prompt.unwrap().1.clone()
        };
        let words: Vec<_> = approval.parts.iter().map(words).collect();
        assert_eq!(words, ["One", "Two", "Three"]);
        assert!(approval.arguments[0].1.contains("$0.12"), "{approval:?}");
        Answer::Without(vec![1])
    });
    let told = results[0].as_ref().unwrap();
    assert!(told.contains("2. the user left this one out"), "{told}");
    assert_eq!(questions, 1);
    assert_eq!(asked.lock().unwrap().len(), 2);
    let still = design.state.project().still_of(design.clip).unwrap();
    let nodes = &still.graphic().unwrap().nodes;
    assert_eq!(nodes.len(), 3);
    let sizes = nodes[1..].iter().map(|node| design.shown(node.id));
    let sizes: Vec<_> = sizes.map(|frame| (frame.width(), frame.height())).collect();
    assert_eq!(sizes, [(300, 200), (100, 100)], "exactly as asked for");

    let many = json!({ "kind": "picture", "prompt": "x", "more": vec![json!({}); 8] });
    assert!(design.ask(&works, vec![many], |_| panic!("too many"))[0].is_err());
}

#[test]
fn a_wrong_answer_changes_nothing_and_its_file_is_kept() {
    let mut design = design();
    let flat = || Frame::filled(900, 300, RED).unwrap();
    let mut answers = vec![answer(&[flat()]), answer(&[flat()])].into_iter();
    let (address, _) = provider_that(2, move |_| answers.next().unwrap());
    let folder = tempfile::tempdir().unwrap();
    let works = ready(folder.path(), address);
    works.store.as_ref().unwrap().remove("u2netp").unwrap();
    let before = design.state.project().clone();
    let wishes = vec![
        design.wish(json!({ "task": "change", "prompt": "Red" })),
        // It says that it is see-through, and is not.
        json!({ "kind": "picture", "task": "cutout", "prompt": "A boat", "clip": design.clip }),
    ];
    let results = design.ask(&works, wishes, |_| Answer::Decision(Decision::Once));
    let error = |at: usize| results[at].as_ref().unwrap_err();
    assert!(error(0).contains("another shape"), "{results:?}");
    assert!(error(1).contains("did not come see-through"), "{results:?}");
    assert_eq!(design.state.project(), &before);
    let project = design.state.folder().unwrap();
    let told = works.purse.told(Some(project));
    assert!(told.cents > 0 && told.notes.len() == 2, "{:?}", told.notes);
    for note in told.notes {
        let file = note.split("The file is ").nth(1).unwrap();
        assert!(Path::new(file).exists(), "{note}");
    }
}

#[test]
fn the_panel_waits_for_a_yes_to_these_pictures() {
    let mut design = design();
    let (address, asked) = provider_that(1, |body| answer(&painted(body)));
    let folder = tempfile::tempdir().unwrap();
    let works = ready(folder.path(), address);
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let mut order = json!({ "maker": "gemini",
        "wish": { "kind": "picture", "task": "change", "prompt": "Red" },
        "site": { "clip": design.clip, "layer": design.layer } });
    let price = works.price(&design.state, &order);
    assert_eq!(price["pictures"], 1, "{price}");
    order["cents"] = price["cents"].clone();
    for yes in [false, true] {
        let job = jobs.begin(works.clone(), &design.state, &order).unwrap();
        let limit = Instant::now() + Duration::from_secs(30);
        let shown = loop {
            jobs.poll(&works, &mut design.state);
            let shown = jobs.json(design.state.opened())[0].clone();
            if shown["state"] == "asking" {
                break shown;
            }
            assert!(Instant::now() < limit, "{shown}");
            std::thread::sleep(Duration::from_millis(5));
        };
        let file = shown["pictures"][0].as_str().unwrap();
        let picture = std::fs::read(file).unwrap();
        assert!(asked.lock().unwrap().is_empty(), "sent before the answer");
        jobs.answer(job, yes);
        let done = wait_for(&mut jobs, &works, &mut design.state);
        assert!(!Path::new(file).exists());
        if yes {
            assert_eq!(done[0]["state"], "done", "{done}");
            assert_eq!(done[0]["layers"], json!([design.layer]));
            assert_eq!(sent(&asked.lock().unwrap()[0]), [picture]);
        } else {
            assert_eq!(done, json!([]));
        }
    }
    assert_eq!(design.shown(design.layer).pixel(0, 0), Some(RED));
    let _ = &design.folder;
}

#[cfg(feature = "connect")]
#[test]
fn a_program_from_outside_gets_the_tool_while_there_is_a_maker_and_a_project() {
    use reframe_tools::desk::Turn;

    let folder = tempfile::tempdir().unwrap();
    let works = works(folder.path(), false, None);
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("connected", Policy::new(Mode::Plan));
    let makers = crate::connect::Makers::default();
    let extra = makers.for_others(&caller);
    assert!(extra.tools().is_empty());
    makers.set(&works, Some(folder.path()));
    assert_eq!(extra.tools()[0].0, MAKE);
    let turn = Turn {
        name: TURN.to_owned(),
        label: "x".to_owned(),
    };
    let call = |name| extra.call(&turn, name, &json!({ "kind": "song" }), &CancelToken::new());
    assert!(
        call("get_project").is_none(),
        "the project's own tools stay as they are"
    );
    assert!(call(MAKE).unwrap().is_err());
    makers.set(&works, None);
    assert!(extra.tools().is_empty());
}

#[test]
fn several_answers_are_paid_for_and_taken_in_together() {
    let mut design = design();
    let mut tone = 0;
    let (address, asked) = provider_that(4, move |body| {
        tone += 40;
        let size = painted(body).remove(0);
        answer(&[Frame::filled(size.width(), size.height(), [tone, 0, 0, 255]).unwrap()])
    });
    let folder = tempfile::tempdir().unwrap();
    let works = ready(folder.path(), address);
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let mut order = json!({ "maker": "gemini", "count": 3,
        "wish": { "kind": "picture", "task": "change", "prompt": "Red" },
        "site": { "clip": design.clip, "layer": design.layer } });
    let one = {
        let mut one = order.clone();
        one["count"] = 1.into();
        works.price(&design.state, &one)["cents"].as_u64().unwrap()
    };
    order["cents"] = works.price(&design.state, &order)["cents"].clone();
    assert_eq!(order["cents"], 3 * one);
    let job = jobs.begin(works.clone(), &design.state, &order).unwrap();
    let limit = Instant::now() + Duration::from_secs(30);
    while jobs.json(design.state.opened())[0]["state"] != "asking" {
        jobs.poll(&works, &mut design.state);
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        jobs.json(design.state.opened())[0]["layer"],
        json!(design.layer)
    );
    jobs.answer(job, true);
    let done = wait_for(&mut jobs, &works, &mut design.state);
    assert_eq!(done[0]["state"], "done", "{done}");
    // The picture from before and three new ones, of the same wish.
    let groups = design.state.project().assets.iter();
    let groups = groups.filter_map(|own| Some(own.made.as_ref()?.how.as_ref()?.group));
    let groups: Vec<_> = groups.collect();
    assert!(groups.len() == 3 && groups[0] != 0 && groups.iter().all(|own| *own == groups[0]));
    assert_eq!(
        design.shown(design.layer).pixel(0, 0),
        Some([40, 0, 0, 255])
    );
    let project = design.state.folder().unwrap().to_path_buf();
    assert_eq!(works.purse.told(Some(&project)).cents, 3 * one);

    // The agent goes on with what the user made, from the picture before it.
    let wish = design.wish(json!({ "task": "change", "prompt": "Blue", "again": true }));
    let results = design.ask(&works, vec![wish], |_| Answer::Decision(Decision::Once));
    assert!(results[0].is_ok(), "{results:?}");
    let asked = asked.lock().unwrap();
    assert_eq!(
        sent(&asked[3]),
        sent(&asked[0]),
        "the same picture as at first"
    );
}

/// Without a service and without a question, and the rest of the picture stays as it was here too.
#[test]
fn the_model_on_this_device_does_it_without_sending_anything() {
    let mut design = design();
    let folder = tempfile::tempdir().unwrap();
    let works = works(folder.path(), false, None);
    let old = design.shown(design.layer);
    let like = design.asset();
    let wishes = vec![
        design.wish(json!({ "task": "fill", "area": AREA })),
        design.wish(json!({ "task": "extend", "extend": [30, 0, 0, 0] })),
    ];
    let results = design.ask(&works, wishes, |_| panic!("nothing leaves the device"));
    assert!(results.iter().all(Result::is_ok), "{results:?}");
    let now = design.shown(design.layer);
    assert_eq!((now.width(), now.height()), (W + 30, H));
    let blue = Some([9, 99, 199, 255]);
    assert_eq!((now.pixel(280, 140), now.pixel(3, 200)), (blue, blue));
    let kept = |at: u32| {
        let (x, y) = (at % W, at / W);
        let inside = (199..=300).contains(&x) && (99..=180).contains(&y);
        inside || now.pixel(x + 30, y) == old.pixel(x, y)
    };
    assert!((0..W * H).all(kept));

    let wish = design.wish(json!({ "task": "change", "prompt": "Dusk", "references": [like] }));
    let results = design.ask(&works, vec![wish], |_| panic!("nothing leaves the device"));
    assert!(results[0].is_ok(), "{results:?}");
    assert_eq!(design.shown(design.layer).pixel(300, 200), blue);
    let made = design
        .state
        .project()
        .assets
        .last()
        .unwrap()
        .made
        .clone()
        .unwrap();
    assert_eq!(
        (made.prompt.as_str(), made.by.as_str()),
        ("Dusk", "This device")
    );
    assert!(made.how.unwrap().seed.is_some());
    // What it cannot do is said, and is not tried.
    let wish = design.wish(json!({ "task": "enlarge" }));
    assert!(design.ask(&works, vec![wish], |_| panic!("nobody can"))[0].is_err());
}
