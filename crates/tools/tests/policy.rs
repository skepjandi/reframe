#![allow(clippy::unwrap_used, clippy::panic)]
//! What an agent may do, and that nothing gets around it.

mod common;

use common::Bench;
use reframe_tools::policy::{Decision, Mode, Policy, Step};
use reframe_tools::{Code, Effect, Result, catalogue};
use serde_json::{Value, json};

fn ask(bench: &mut Bench, policy: &mut Policy, tool: &str, arguments: Value) -> Result<Step> {
    policy.start(&mut bench.state, &bench.turn, tool, &arguments)
}

fn edit(bench: &Bench) -> Value {
    json!({
        "label": "Mark", "base_revision": bench.state.revision(),
        "edits": [{ "do": "add_marker", "at": "1" }]
    })
}

fn code(result: Result<Step>) -> Option<Code> {
    result.err().map(|error| error.code)
}

#[test]
fn planning_changes_nothing() {
    let mut bench = Bench::new();
    let mut plan = Policy::new(Mode::Plan);
    let before = bench.state.project().clone();
    let batch = edit(&bench);
    assert_eq!(
        code(ask(&mut bench, &mut plan, "apply_edits", batch.clone())),
        Some(Code::Refused)
    );
    let export = json!({ "name": "x" });
    assert_eq!(
        code(ask(&mut bench, &mut plan, "export", export)),
        Some(Code::Refused)
    );
    let mut trial = batch;
    trial["dry_run"] = true.into();
    assert!(matches!(
        ask(&mut bench, &mut plan, "apply_edits", trial),
        Ok(Step::Started(_))
    ));
    assert_eq!(bench.state.project(), &before);
}

#[test]
fn a_file_is_asked_for_and_the_question_shows_the_real_arguments() {
    let mut bench = Bench::new();
    let mut policy = Policy::new(Mode::Edit);
    let arguments = json!({ "name": "Holiday", "short_side": 720 });
    let Ok(Step::Ask(approval)) = ask(&mut bench, &mut policy, "export", arguments) else {
        panic!("an export is asked for");
    };
    assert_eq!(
        (approval.tool.as_str(), approval.effect),
        ("export", Effect::File)
    );
    let shown = [("name", "Holiday"), ("short_side", "720")];
    let shown = shown.map(|(name, value)| (name.to_owned(), value.to_owned()));
    assert_eq!(approval.arguments, shown);

    let (state, turn) = (&mut bench.state, &bench.turn);
    let no = policy.decide(approval.id, Decision::No, state, turn);
    assert_eq!(no.err().map(|e| e.code), Some(Code::Refused));
    // An answer counts once.
    let again = policy.decide(approval.id, Decision::Once, state, turn);
    assert_eq!(again.err().map(|e| e.code), Some(Code::NotNow));
    assert!(!bench.folder.path().join("project/exports").exists());
}

#[test]
fn allowing_a_tool_for_the_conversation_allows_no_other() {
    let mut bench = Bench::new();
    let mut policy = Policy::new(Mode::Ask);
    let batch = edit(&bench);
    let Ok(Step::Ask(approval)) = ask(&mut bench, &mut policy, "apply_edits", batch) else {
        panic!("every edit is asked for");
    };
    let allow = Decision::Conversation;
    let done = policy.decide(approval.id, allow, &mut bench.state, &bench.turn);
    assert!(done.is_ok());
    let batch = edit(&bench);
    assert!(matches!(
        ask(&mut bench, &mut policy, "apply_edits", batch),
        Ok(Step::Started(_))
    ));
    let export = json!({ "name": "x" });
    assert!(matches!(
        ask(&mut bench, &mut policy, "export", export),
        Ok(Step::Ask(_))
    ));
    // Another conversation starts without it.
    let batch = edit(&bench);
    let mut other = Policy::new(Mode::Ask);
    assert!(matches!(
        ask(&mut bench, &mut other, "apply_edits", batch),
        Ok(Step::Ask(_))
    ));
}

#[test]
fn a_question_does_not_survive_a_change_of_mode() {
    let mut bench = Bench::new();
    let mut policy = Policy::new(Mode::Edit);
    let Ok(Step::Ask(approval)) = ask(&mut bench, &mut policy, "export", json!({ "name": "x" }))
    else {
        panic!("an export is asked for");
    };
    policy.set_mode(Mode::Plan);
    let late = policy.decide(approval.id, Decision::Once, &mut bench.state, &bench.turn);
    assert!(late.is_err());
}

#[test]
fn a_helper_never_has_more_rights_than_who_started_it() {
    let mut bench = Bench::new();
    let main = Policy::new(Mode::Edit);
    let mut scout = main.narrowed(&["look", "get_project", "apply_edits"], Effect::Read);
    assert!(scout.offers("look") && !scout.offers("export"));
    let batch = edit(&bench);
    assert_eq!(
        code(ask(&mut bench, &mut scout, "apply_edits", batch)),
        Some(Code::Refused)
    );
    let export = json!({ "name": "x" });
    assert_eq!(
        code(ask(&mut bench, &mut scout, "export", export.clone())),
        Some(Code::Refused)
    );
    assert!(ask(&mut bench, &mut scout, "get_project", json!({})).is_ok());
    // Asking for more again does not bring it back.
    let mut inner = scout.narrowed(&["look", "export", "apply_edits"], Effect::Cost);
    assert!(!inner.offers("export"));
    let batch = edit(&bench);
    assert_eq!(
        code(ask(&mut bench, &mut inner, "apply_edits", batch)),
        Some(Code::Refused)
    );
    // An approval of the main agent is not one for its helpers.
    let allowed = Policy::alone(Mode::Edit, ["export"]);
    let mut helper = allowed.narrowed(&["export"], Effect::File);
    assert_eq!(
        code(ask(&mut bench, &mut helper, "export", export)),
        Some(Code::Refused)
    );
}

#[test]
fn with_nobody_to_ask_the_answer_is_no() {
    let mut bench = Bench::new();
    let mut policy = Policy::alone(Mode::Edit, []);
    let export = json!({ "name": "x" });
    assert_eq!(
        code(ask(&mut bench, &mut policy, "export", export.clone())),
        Some(Code::Refused)
    );
    let mut allowed = Policy::alone(Mode::Edit, ["export"]);
    let batch = edit(&bench);
    assert!(ask(&mut bench, &mut allowed, "apply_edits", batch).is_ok());
}

#[test]
fn an_unknown_tool_is_refused_in_every_mode() {
    let mut bench = Bench::new();
    for mode in [Mode::Plan, Mode::Edit, Mode::Ask] {
        for tool in [
            "shell",
            "read_file",
            "set_mode",
            "approve",
            "",
            "Export",
            "export ",
        ] {
            let refused = ask(&mut bench, &mut Policy::new(mode), tool, json!({}));
            assert_eq!(code(refused), Some(Code::UnknownTool), "{tool}");
        }
    }
}

/// The table in the wiki says that no tool of ours reaches the network or costs money.
#[test]
fn no_tool_of_ours_leaves_the_computer() {
    assert!(catalogue().iter().all(|tool| tool.effect <= Effect::File));
}
