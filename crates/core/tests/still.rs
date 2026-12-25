#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Stills: graphics that stand on no track.

use reframe_core::graphic::{Graphic, Node, NodeKind};
use reframe_core::history::{History, HistoryLimits};
use reframe_core::merge::merge;
use reframe_core::op::ChangeKind;
use reframe_core::still::{Still, Translation, Words};
use reframe_core::text::TextContent;
use reframe_core::{Id, OpError, Operation, Project, apply};
use serde_json::json;

fn title(text: &str) -> Graphic {
    let mut graphic = Graphic::new(1280.0, 720.0);
    let content = TextContent::new(text);
    let mut node = Node::new(NodeKind::Text {
        content: Box::new(content),
        fit: Default::default(),
        vertical: Default::default(),
    });
    node.name = "title".to_owned();
    graphic.nodes.push(node);
    graphic
}

fn with_still() -> (Project, Id) {
    let mut project = Project::untitled();
    let still = Box::new(Still::new("Thumbnail", 1280, 720, title("Hello")));
    apply(&mut project, Operation::AddStill { still }).unwrap();
    let id = project.stills[0].id;
    (project, id)
}

fn node_of(still: &Still) -> Id {
    still.graphic().unwrap().nodes[0].id
}

fn words(still: &Still) -> String {
    let NodeKind::Text { content, .. } = &still.graphic().unwrap().nodes[0].kind else {
        panic!("no text")
    };
    content.text.clone()
}

#[test]
fn what_edits_a_graphic_edits_a_still_and_undo_takes_it_back() {
    let (mut project, id) = with_still();
    let still = project.still(id).unwrap();
    let (clip, node) = (still.clip.id, node_of(still));
    let mut history = History::new(HistoryLimits::default());
    let changes = json!({ "kind": { "type": "text", "content": { "text": "Bread" } } });
    let change = Operation::UpdateNode {
        clip,
        node,
        changes: serde_json::from_value(changes).unwrap(),
    };
    let changed = history.apply(&mut project, change, None).unwrap();
    assert_eq!(words(project.still(id).unwrap()), "Bread");
    assert_eq!(changed.changes.kinds, [ChangeKind::Stills]);
    history.undo(&mut project).unwrap();
    assert_eq!(words(project.still(id).unwrap()), "Hello");
}

#[test]
fn nothing_can_be_made_to_move_in_a_still() {
    let (mut project, id) = with_still();
    let clip = project.still(id).unwrap().clip.id;
    let before = project.clone();
    let key =
        json!({ "op": "set_keyframe", "clip": clip, "path": "opacity", "time": 0, "value": 0.5 });
    let animation = Operation::AddAnimations {
        clip,
        animations: Vec::new(),
    };
    for op in [serde_json::from_value(key).unwrap(), animation] {
        assert_eq!(apply(&mut project, op).unwrap_err(), OpError::StillMoves);
    }
    assert_eq!(project, before);
}

#[test]
fn a_still_is_no_part_of_the_video() {
    let (mut project, id) = with_still();
    let clip = project.still(id).unwrap().clip.id;
    assert_eq!((project.duration().0, project.clip_count()), (0, 0));
    let split = Operation::DeleteClip {
        clip,
        ripple: false,
    };
    assert_eq!(
        apply(&mut project, split).unwrap_err(),
        OpError::MissingClip(clip)
    );
    assert_eq!(project.stills.len(), 1);
}

#[test]
fn a_copy_in_another_size_has_its_own_ids_and_keeps_its_translations() {
    let (mut project, id) = with_still();
    let mut still = project.still(id).unwrap().clone();
    let german = Words {
        node: node_of(&still),
        text: "Hallo".to_owned(),
    };
    let gone = Words {
        node: Id(9999),
        text: "nobody".to_owned(),
    };
    still.languages.push(Translation {
        language: "de".to_owned(),
        words: vec![german, gone],
    });
    apply(
        &mut project,
        Operation::SetStill {
            still: Box::new(still.clone()),
        },
    )
    .unwrap();
    (still.width, still.height) = (1080, 1920);
    apply(
        &mut project,
        Operation::AddStill {
            still: Box::new(still),
        },
    )
    .unwrap();
    let [first, copy] = &project.stills[..] else {
        panic!("{:?}", project.stills)
    };
    assert_ne!(node_of(first), node_of(copy));
    assert_eq!(copy.languages[0].words.len(), 1);
    assert_eq!(copy.languages[0].words[0].node, node_of(copy));
    let shown = copy.as_project(&project, Some("de"));
    shown.validate().unwrap();
    assert_eq!((shown.canvas.width, shown.canvas.height), (1080, 1920));
    let json = shown.to_json().unwrap();
    assert!(json.contains("Hallo") && !json.contains("Hello"));
    let other = copy.as_project(&project, Some("fr")).to_json().unwrap();
    assert!(
        other.contains("Hello"),
        "a language without words keeps the first ones"
    );
}

#[test]
fn what_cannot_be_written_is_refused() {
    let (project, id) = with_still();
    let still = project.still(id).unwrap();
    let refused = |change: &dyn Fn(&mut Still)| {
        let mut project = project.clone();
        let mut still = Box::new(still.clone());
        change(&mut still);
        apply(&mut project, Operation::SetStill { still }).is_err()
    };
    assert!(
        !refused(&|still| still.width = 1281),
        "odd sizes are what Apple asks for"
    );
    assert!(refused(&|still| still.width = 0));
    assert!(refused(
        &|still| (still.width, still.height) = (16_000, 8_000)
    ));
    assert!(
        refused(&|still| still.slices = 7),
        "1280 does not divide by 7"
    );
    assert!(refused(&|still| still.name = " ".to_owned()));
    let language = |language: &str| Translation {
        language: language.to_owned(),
        words: Vec::new(),
    };
    assert!(refused(&|still| still.languages = vec![language("../de")]));
    assert!(refused(
        &|still| still.languages = vec![language("de"), language("DE")]
    ));
    assert!(!refused(
        &|still| still.languages = vec![language("pt-BR"), language("de")]
    ));
}

#[test]
fn stills_are_saved_and_two_versions_of_a_project_merge_them() {
    let (base, id) = with_still();
    let read = Project::from_json(&base.to_json().unwrap()).unwrap();
    assert_eq!(read, base);
    let (mut mine, mut draft) = (base.clone(), base.clone());
    let still = Box::new(Still::new("Cover", 1080, 1920, title("Cover")));
    apply(&mut mine, Operation::AddStill { still }).unwrap();
    apply(&mut draft, Operation::RemoveStill { still: id }).unwrap();
    let merged = merge(&base, &mine, &draft).unwrap();
    let names: Vec<&str> = merged
        .stills
        .iter()
        .map(|still| still.name.as_str())
        .collect();
    assert_eq!(names, ["Cover"]);
}
