//! `reframe agent eval`: gives an agent the tasks of a suite and grades the projects that come out.
//! It costs money and its results vary, so it never runs in CI. What runs there is `--check`, which
//! holds the graders against solutions and mistakes that each task brings along.

mod compare;
mod design;
mod footage;
mod grade;
mod graphics;
mod painter;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use clap::Args;
use reframe_agent::conversation::{Conversation, Outcome};
use reframe_agent::engine::{Event, Message};
use reframe_core::{ClipKind, Id, Project, ProjectKind};
use reframe_media::CancelToken;
use reframe_session::audio_engine::silent_factory;
use reframe_session::begin::NewProject;
use reframe_session::check::{Code, Target};
use reframe_session::state::EditorState;
use reframe_tools::Started;
use reframe_tools::policy::{Mode, Policy, Step};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_cmd::{Crew, HelperArgs, ModelArgs, seat};
pub use compare::{CompareArgs, compare};
use footage::{Footage, Reader};
use grade::{Check, Truth, grade};
pub use painter::Painter;

/// The middle 95 percent of a normal distribution, in standard deviations.
const SPREAD: f64 = 1.96;
const PATIENCE: Duration = Duration::from_secs(120);

#[derive(Args)]
pub struct EvalArgs {
    /// A folder with footage.toml and one .toml file for each task.
    #[arg(long, default_value = "evals/basic")]
    suite: PathBuf,
    /// Projects, conversations and results go here.
    #[arg(long, default_value = "eval-results")]
    out: PathBuf,
    /// How often each task is done. Once says little.
    #[arg(long, default_value_t = 3)]
    repeat: u32,
    /// Only tasks whose name contains this.
    #[arg(long)]
    only: Option<String>,
    /// Work without skills, to compare.
    #[arg(long)]
    no_skills: bool,
    /// Without the stand-in for a model that makes pictures, in the tasks for designs. It paints boxes
    /// with a label and costs nothing.
    #[arg(long)]
    no_pictures: bool,
    #[command(flatten)]
    model: ModelArgs,
    #[command(flatten)]
    helpers: HelperArgs,
}

#[derive(Args)]
pub struct CheckArgs {
    /// A folder with footage.toml and one .toml file for each task.
    #[arg(long, default_value = "evals/basic")]
    suite: PathBuf,
    #[arg(long)]
    only: Option<String>,
}

type Edits = Vec<Value>;

/// Something the user does while the agent works.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Meanwhile {
    /// After the agent used so many tools.
    after: u32,
    edits: Edits,
}

/// One mistake, made on top of the solution, and the checks that have to find it, and no others.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Defect {
    /// Instead of the solution, not on top of it.
    #[serde(default)]
    alone: bool,
    edits: Edits,
    fails: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    #[serde(skip)]
    name: String,
    /// What the user says, one message after the other.
    ask: Vec<String>,
    #[serde(default)]
    media: Vec<String>,
    /// The project is a design of this size, and not a video.
    design: Option<[u32; 2]>,
    /// The size of the still that is graded, when it is not the first one.
    judged: Option<[u32; 2]>,
    /// How the project is before that.
    #[serde(default)]
    setup: Edits,
    meanwhile: Option<Meanwhile>,
    expect: Vec<Check>,
    /// One way to do it, in batches.
    solution: Vec<Edits>,
    #[serde(default)]
    defect: Vec<Defect>,
}

struct Suite {
    footage: Footage,
    tasks: Vec<Task>,
}

fn say(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Suite {
    fn read(folder: &Path, only: Option<&str>) -> Result<Suite, String> {
        let text = |file: &Path| {
            std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))
        };
        let known = folder.join("footage.toml");
        let footage = Footage::read(&text(&known)?).map_err(|e| format!("footage.toml: {e}"))?;
        let entries = std::fs::read_dir(folder).map_err(say)?.flatten();
        let mut files: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
        files.retain(|file| file.extension().is_some_and(|e| e == "toml") && *file != known);
        files.sort();
        let mut tasks = Vec::new();
        for file in files {
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            if only.is_some_and(|only| !name.contains(only)) {
                continue;
            }
            let task: Task =
                toml::from_str(&text(&file)?).map_err(|error| format!("{name}: {error}"))?;
            tasks.push(Task {
                name: name.into_owned(),
                ..task
            });
        }
        if tasks.is_empty() {
            return Err("there is no such task".to_owned());
        }
        Ok(Suite { footage, tasks })
    }
}

/// A project as the task describes it.
struct Stage {
    state: EditorState,
    media: BTreeMap<String, Id>,
    /// Before anybody was asked for anything.
    before: Project,
    /// As the user left it, when they did something meanwhile.
    by_hand: Option<Project>,
}

/// The still that is graded, as a project of its own. A video stays what it is.
fn judged(task: &Task, project: &Project) -> Option<Project> {
    if task.design.is_none() {
        return Some(project.clone());
    }
    let mut stills = project.stills.iter();
    let still = match task.judged {
        // The last one: a second try takes the place of the first.
        Some([w, h]) => stills.rfind(|still| (still.width, still.height) == (w, h)),
        None => stills.next(),
    };
    Some(still?.as_project(project, None))
}

impl Stage {
    fn set(task: &Task, footage: &Footage, files: &Path, folder: &Path) -> Result<Stage, String> {
        std::fs::create_dir_all(files).map_err(say)?;
        let mut state = EditorState::with_audio(silent_factory());
        state.set_speech_engine(Arc::new(Reader(footage.clone())));
        let kind = match task.design {
            Some(_) => ProjectKind::Design,
            None => ProjectKind::Video,
        };
        let [width, height] = task.design.unwrap_or([1920, 1080]);
        let wanted = NewProject {
            name: Some(task.name.clone()),
            kind,
            size: Some((width, height)),
            ..NewProject::default()
        };
        state
            .start_project(wanted, Some(folder), false)
            .map_err(say)?;
        let mut media = BTreeMap::new();
        for name in &task.media {
            let file = footage.make(name, files)?;
            let report = state.import_media(&[file]).map_err(say)?;
            let id = report.imported.first();
            media.insert(name.clone(), *id.ok_or("the footage was not imported")?);
        }
        let before = state.project().clone();
        let mut stage = Stage {
            state,
            media,
            before,
            by_hand: None,
        };
        if !task.setup.is_empty() {
            stage.edit(&task.setup)?;
        }
        stage.before = stage.state.project().clone();
        stage.state.save_project().map_err(say)?;
        Ok(stage)
    }

    /// `@name` is a media file, `@clip:name` the first clip that shows it.
    fn resolve(&self, value: &Value) -> Result<Value, String> {
        Ok(match value {
            Value::String(text) if text == "@graphic" => {
                let tracks = self.state.project().timeline.tracks();
                let mut clips = tracks.flat_map(|(track, _)| &track.clips);
                let clip = clips.find(|clip| matches!(clip.kind, ClipKind::Graphic(_)));
                let still = self.state.project().stills.first();
                let clip = clip.or(still.map(|still| &still.clip));
                clip.ok_or("there is no graphic")?.id.0.into()
            }
            Value::String(text) if text == "@last" => {
                let still = self.state.project().stills.last();
                still.ok_or("there is no still")?.clip.id.0.into()
            }
            Value::String(text) if text.starts_with('@') => {
                let name = &text[1..];
                let id = match name.strip_prefix("clip:") {
                    Some(name) => {
                        let media = self.media.get(name).copied();
                        let tracks = self.state.project().timeline.tracks();
                        let mut clips = tracks.flat_map(|(track, _)| &track.clips);
                        let clip = clips.find(|clip| media.is_some() && clip.asset() == media);
                        clip.map(|clip| clip.id)
                    }
                    None => self.media.get(name).copied(),
                };
                id.ok_or_else(|| format!("there is no {text}"))?.0.into()
            }
            Value::Array(items) => {
                let items: Result<Vec<Value>, String> =
                    items.iter().map(|item| self.resolve(item)).collect();
                items?.into()
            }
            Value::Object(fields) => {
                let fields = fields.iter();
                let fields = fields.map(|(name, value)| Ok((name.clone(), self.resolve(value)?)));
                Value::Object(fields.collect::<Result<_, String>>()?)
            }
            other => other.clone(),
        })
    }

    /// Edits as an agent makes them, in a turn of their own.
    fn edit(&mut self, edits: &[Value]) -> Result<(), String> {
        // What is drawn goes to a tool of its own, and so does what is generated.
        let alone = |edit: &Value| edit["do"] == "draw" || edit["do"] == "generate";
        for batch in edits.chunk_by(|a, b| !alone(a) && !alone(b)) {
            match batch {
                [one] if one["do"] == "generate" => self.generate(one)?,
                _ => self.batch(batch)?,
            }
        }
        Ok(())
    }

    /// `{do = "generate", prompt, shape, as}`: a picture of the stand-in, called `as` from then on.
    fn generate(&mut self, edit: &Value) -> Result<(), String> {
        let mut wish = edit.clone();
        if let Some(wish) = wish.as_object_mut() {
            wish.remove("do");
            wish.remove("as");
            wish.insert("kind".into(), "picture".into());
        }
        let name = edit["as"]
            .as_str()
            .ok_or("say what it is called with `as`")?;
        let place = self.state.folder().ok_or("the project has no folder")?;
        let (file, made) = painter::paint(&wish, &place.join("painted"))?;
        let id = self.state.import_made(&file, made).map_err(say)?;
        self.media.insert(name.to_owned(), id);
        Ok(())
    }

    fn batch(&mut self, edits: &[Value]) -> Result<(), String> {
        let edits: Result<Vec<Value>, String> =
            edits.iter().map(|edit| self.resolve(edit)).collect();
        let edits = edits?;
        let revision = self.state.revision();
        let (tool, batch) = match edits.as_slice() {
            [Value::Object(draw)] if draw["do"] == "draw" => {
                let mut draw = draw.clone();
                draw.remove("do");
                draw.insert("label".into(), "Draw".into());
                draw.insert("base_revision".into(), revision.into());
                ("edit_graphic", Value::Object(draw))
            }
            _ => (
                "apply_edits",
                json!({ "label": "Edit", "base_revision": revision, "edits": edits }),
            ),
        };
        let turn = self.state.begin_turn("task", "Edit");
        let step = Policy::new(Mode::Edit).start(&mut self.state, &turn, tool, &batch);
        self.state.end_turn(&turn);
        match step {
            Ok(Step::Started(Started::Done(_))) => Ok(()),
            Ok(_) => Err("an edit has to be over at once".to_owned()),
            Err(error) => Err(format!("{}: {batch}", error.message)),
        }
    }

    /// Mistakes in what is drawn, as `check_edit` finds them.
    fn flaws(&self) -> Vec<String> {
        let report = self.state.check(Target::default(), None);
        let report = report.and_then(|check| check.run(&CancelToken::new()));
        let about = [
            Code::TextCutOff,
            Code::TextTooSmall,
            Code::TextTooBrief,
            Code::TextOverlap,
            Code::TextLowContrast,
            Code::LeavesPicture,
            Code::PartsCollide,
            Code::TooMuchAtOnce,
        ];
        match report {
            Ok(report) => {
                let found = report.findings.into_iter();
                let found = found.filter(|finding| about.contains(&finding.code));
                found.map(|finding| finding.message).collect()
            }
            Err(error) => vec![format!("it cannot be checked: {error}")],
        }
    }

    /// Mistakes in the still that is graded.
    fn flaws_of_design(&self, after: &Project) -> Vec<String> {
        let clip = after.timeline.main.clips.first().map(|clip| clip.id);
        let still = clip.and_then(|clip| self.state.project().still_of(clip));
        let Some(still) = still else {
            return vec!["there is nothing to check".to_owned()];
        };
        let report = self.state.check_still(still.id);
        match report.and_then(|check| check.run(&CancelToken::new())) {
            Ok(report) => report.findings.into_iter().map(|own| own.message).collect(),
            Err(error) => vec![format!("it cannot be checked: {error}")],
        }
    }

    fn grade(&self, task: &Task, footage: &Footage, files: &Path) -> Vec<Graded> {
        let mut truth = Truth::new(footage, self.media.clone(), self.state.root());
        truth.files = files.to_path_buf();
        let whole = self.state.project();
        let missing = || Graded {
            check: "judged",
            wrong: Some("there is no still of the size that was asked for".to_owned()),
        };
        let Some(after) = judged(task, whole) else {
            return vec![missing()];
        };
        // Of another size nothing was there before.
        let before = judged(task, &self.before).unwrap_or_else(Project::untitled);
        truth.by_hand = self.by_hand.as_ref().and_then(|own| judged(task, own));
        if task.expect.iter().any(|c| matches!(c, Check::WellMade)) {
            truth.flaws = match task.design {
                Some(_) => self.flaws_of_design(&after),
                None => self.flaws(),
            };
        }
        let checks = task.expect.iter().map(|check| Graded {
            check: check.name(),
            wrong: match check {
                Check::Unchanged => grade(check, &self.before, whole, &truth).err(),
                _ => grade(check, &before, &after, &truth).err(),
            },
        });
        checks.collect()
    }
}

#[derive(Debug, Clone, Serialize)]
struct Graded {
    check: &'static str,
    /// Nothing when it passed.
    wrong: Option<String>,
}

fn wrong(graded: &[Graded]) -> Vec<String> {
    let wrong = graded.iter().filter_map(|graded| {
        let reason = graded.wrong.as_ref()?;
        Some(format!("{}: {reason}", graded.check))
    });
    wrong.collect()
}

// ---------------------------------------------------------------- the graders themselves

/// Holds the graders against what each task brings along: the solution passes, the project as it was
/// does not, and every mistake is found by the check that is there for it.
pub fn check(args: &CheckArgs) -> Result<(), String> {
    let suite = Suite::read(&args.suite, args.only.as_deref())?;
    let place = std::env::temp_dir().join(format!("reframe-eval-{}", std::process::id()));
    let results = check_tasks(&suite, &place);
    let _ = std::fs::remove_dir_all(&place);
    let mut problems = Vec::new();
    let mut proven = 0;
    for (task, result) in suite.tasks.iter().zip(results?) {
        match result {
            Ok(count) => proven += count,
            Err(problem) => problems.push(format!("{}: {problem}", task.name)),
        }
    }
    if problems.is_empty() {
        println!(
            "{} tasks: every solution passes, and {proven} mistakes are found",
            suite.tasks.len()
        );
        return Ok(());
    }
    Err(problems.join("\n"))
}

/// One result for each task, several at a time.
fn check_tasks(suite: &Suite, place: &Path) -> Result<Vec<Result<usize, String>>, String> {
    // Made before the threads begin, which share it.
    let files = place.join("footage");
    std::fs::create_dir_all(&files).map_err(say)?;
    let media: BTreeSet<&String> = suite.tasks.iter().flat_map(|task| &task.media).collect();
    for name in media {
        suite.footage.make(name, &files)?;
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(task) = suite.tasks.get(index) else {
                return done;
            };
            done.push((index, check_task(task, &suite.footage, place)));
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let mut results = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let results = threads.into_iter().map(std::thread::ScopedJoinHandle::join);
        results.collect::<Result<Vec<_>, _>>()
    })
    .map_err(|_| "a grader broke")?
    .concat();
    results.sort_by_key(|(index, _)| *index);
    Ok(results.into_iter().map(|(_, result)| result).collect())
}

fn check_task(task: &Task, footage: &Footage, place: &Path) -> Result<usize, String> {
    let files = place.join("footage");
    let mut number = 0;
    let mut stage = || {
        number += 1;
        let folder = place.join(format!("{}-{number}", task.name));
        Stage::set(task, footage, &files, &folder)
    };
    let solve = |stage: &mut Stage| {
        if let Some(meanwhile) = &task.meanwhile {
            stage.edit(&meanwhile.edits)?;
            stage.by_hand = Some(stage.state.project().clone());
        }
        task.solution.iter().try_for_each(|batch| stage.edit(batch))
    };
    let mut solved = stage()?;
    if !task.solution.is_empty() {
        let untouched = wrong(&solved.grade(task, footage, &files));
        if untouched.is_empty() {
            return Err("it is solved before anybody did anything".to_owned());
        }
    }
    solve(&mut solved)?;
    let left = wrong(&solved.grade(task, footage, &files));
    if !left.is_empty() {
        return Err(format!("the solution fails: {}", left.join("; ")));
    }
    for defect in &task.defect {
        let mut broken = stage()?;
        if !defect.alone {
            solve(&mut broken)?;
        }
        broken.edit(&defect.edits)?;
        let graded = broken.grade(task, footage, &files);
        let found = graded.iter().filter(|graded| graded.wrong.is_some());
        let found: BTreeSet<&str> = found.map(|graded| graded.check).collect();
        let wanted: BTreeSet<&str> = defect.fails.iter().map(String::as_str).collect();
        if found != wanted {
            return Err(format!(
                "a mistake that {wanted:?} have to find is found by {found:?}: {}",
                wrong(&graded).join("; ")
            ));
        }
    }
    Ok(task.defect.len())
}

// ---------------------------------------------------------------- with a model

#[derive(Debug, Clone, Serialize)]
struct Score {
    task: String,
    /// What the user said.
    asked: Vec<String>,
    attempt: u32,
    passed: bool,
    checks: Vec<Graded>,
    outcome: Outcome,
    /// It said that it was done, and it was not.
    wrongly_done: bool,
    seconds: f64,
    tokens: u64,
    /// In millionths of a dollar, where the price is known.
    cost: Option<u64>,
    calls: u32,
    failed_calls: u32,
    /// Generated by the stand-in, and what they would have cost.
    pictures: usize,
    picture_cents: u64,
    /// It took its own turn back.
    undone: bool,
    /// Its last words.
    said: String,
}

pub fn run(args: EvalArgs) -> Result<(), String> {
    let suite = Suite::read(&args.suite, args.only.as_deref())?;
    let mut crew = args.model.crew(&args.helpers, !args.no_skills)?;
    std::fs::create_dir_all(&args.out).map_err(say)?;
    let files = args.out.join("footage");
    let mut scores = Vec::new();
    for task in &suite.tasks {
        for attempt in 1..=args.repeat.max(1) {
            let folder = args.out.join(format!("{}-{attempt}", task.name));
            if folder.exists() {
                let name = folder.display();
                return Err(format!("{name} is there already; choose another --out"));
            }
            eprintln!("{} {attempt}", task.name);
            crew.painter = task.design.is_some() && !args.no_pictures;
            let mut stage = Stage::set(task, &suite.footage, &files, &folder.join("project"))?;
            let score = one(task, attempt, &mut stage, &crew, &suite.footage, &files)?;
            for reason in wrong(&score.checks) {
                eprintln!("  {reason}");
            }
            let text = serde_json::to_string_pretty(&score).map_err(say)?;
            std::fs::write(folder.join("score.json"), text).map_err(say)?;
            scores.push(score);
        }
    }
    let table = table(&suite, &scores, &crew.staff.main.model);
    std::fs::write(args.out.join("results.md"), &table).map_err(say)?;
    println!("{table}");
    Ok(())
}

fn one(
    task: &Task,
    attempt: u32,
    stage: &mut Stage,
    crew: &Crew,
    footage: &Footage,
    files: &Path,
) -> Result<Score, String> {
    let begun = Instant::now();
    let folder = stage.state.folder().ok_or("the project has no folder")?;
    let place = folder.join("conversations");
    let conversation = Conversation::create(&place).map_err(say)?;
    let (report, events) = channel();
    let messages = task.ask.iter().map(Message::new).collect();
    let on_event = move |event| {
        let _ = report.send(event);
    };
    let mut seat = seat(crew, Mode::Edit, conversation, &place, messages, on_event)?;
    let mut tally = Tally::default();
    let mut waits = task.meanwhile.as_ref();
    while !seat.is_over() {
        let mut now = false;
        seat.desk
            .attend(&mut stage.state, || {
                for event in events.try_iter() {
                    now |= tally.take(event) && waits.is_some_and(|w| tally.done >= w.after);
                }
                now || seat.agent.is_finished()
            })
            .map_err(say)?;
        if now && let Some(meanwhile) = waits.take() {
            stage.edit(&meanwhile.edits)?;
            stage.by_hand = Some(stage.state.project().clone());
        }
    }
    let (outcome, conversation) = seat.end()?;
    for event in events.try_iter() {
        tally.take(event);
    }
    let limit = Instant::now() + PATIENCE;
    while stage.state.footage().progress().is_some() && Instant::now() < limit {
        stage.state.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    stage.state.save_project().map_err(say)?;
    let checks = stage.grade(task, footage, files);
    let passed = outcome == Outcome::Finished && checks.iter().all(|c| c.wrong.is_none());
    let (usage, cost) = conversation.used();
    let made = |project: &Project| project.assets.iter().filter(|a| a.made.is_some()).count();
    let pictures = made(stage.state.project()).saturating_sub(made(&stage.before));
    Ok(Score {
        task: task.name.clone(),
        asked: task.ask.clone(),
        attempt,
        passed,
        wrongly_done: outcome == Outcome::Finished && !passed,
        checks,
        outcome,
        seconds: begun.elapsed().as_secs_f64(),
        tokens: usage.input + usage.output,
        cost,
        calls: tally.calls,
        failed_calls: tally.failed,
        pictures,
        picture_cents: pictures as u64 * painter::CENTS,
        undone: tally.undone,
        said: tally.said,
    })
}

#[derive(Default)]
struct Tally {
    calls: u32,
    done: u32,
    failed: u32,
    undone: bool,
    said: String,
}

impl Tally {
    /// Returns whether a tool was used.
    fn take(&mut self, event: Event) -> bool {
        match event {
            Event::Text(text) => self.said.push_str(&text),
            Event::ToolCalled(call) => {
                self.calls += 1;
                self.said.clear();
                self.undone |= call.arguments["undo_own_turn"] == true;
            }
            Event::ToolDone { output, .. } => {
                self.done += 1;
                self.failed += u32::from(output.is_error);
                return true;
            }
            _ => {}
        }
        false
    }
}

/// Wilson's interval: where the true rate is with 95 percent, also for few tries.
fn interval(passed: usize, tries: usize) -> (f64, f64) {
    if tries == 0 {
        return (0.0, 1.0);
    }
    let (n, rate) = (tries as f64, passed as f64 / tries as f64);
    let square = SPREAD * SPREAD;
    let middle = (rate + square / (2.0 * n)) / (1.0 + square / n);
    let half =
        SPREAD / (1.0 + square / n) * (rate * (1.0 - rate) / n + square / (4.0 * n * n)).sqrt();
    ((middle - half).max(0.0), (middle + half).min(1.0))
}

fn table(suite: &Suite, scores: &[Score], model: &str) -> String {
    let mean = |values: &dyn Fn(&Score) -> f64, of: &[&Score]| {
        of.iter().map(|score| values(score)).sum::<f64>() / of.len().max(1) as f64
    };
    let cost = |of: &[&Score]| {
        let known: Option<u64> = of.iter().map(|score| score.cost).sum();
        known.map_or("?".to_owned(), |cost| {
            format!("${:.3}", cost as f64 / 1e6 / of.len().max(1) as f64)
        })
    };
    let row = |name: &str, of: &[&Score]| {
        let passed = of.iter().filter(|score| score.passed).count();
        let wrongly = of.iter().filter(|score| score.wrongly_done).count();
        let undone = of.iter().filter(|score| score.undone).count();
        format!(
            "| {name} | {passed}/{} | {:.0} s | {:.0}k | {} | {:.1} | {:.1} | {:.1} | {undone} | {wrongly} |\n",
            of.len(),
            mean(&|score| score.seconds, of),
            mean(&|score| score.tokens as f64 / 1000.0, of),
            cost(of),
            mean(&|score| f64::from(score.calls), of),
            mean(&|score| f64::from(score.failed_calls), of),
            mean(&|score| score.pictures as f64, of),
        )
    };
    let mut out = format!(
        "Model: {model}, reframe {}\n\n| Task | Passed | Time | Tokens | Cost | Calls | Failed calls | Pictures | Took back | Said done, was not |\n|---|---|---|---|---|---|---|---|---|---|\n",
        env!("CARGO_PKG_VERSION")
    );
    for task in &suite.tasks {
        let of: Vec<&Score> = scores.iter().filter(|s| s.task == task.name).collect();
        out.push_str(&row(&task.name, &of));
    }
    let all: Vec<&Score> = scores.iter().collect();
    out.push_str(&row("**All**", &all));
    let passed = all.iter().filter(|score| score.passed).count();
    let (low, high) = interval(passed, all.len());
    let _ = writeln!(
        out,
        "\nWith 95 percent the real rate is between {:.0} and {:.0} percent. Two results whose ranges overlap are not different.",
        low * 100.0,
        high * 100.0
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_tries_say_little() {
        let (low, high) = interval(3, 3);
        assert!(low < 0.5 && (high - 1.0).abs() < 1e-9);
        let (low, high) = interval(80, 100);
        assert!(low > 0.7 && high < 0.88);
        assert_eq!(interval(0, 0), (0.0, 1.0));
    }
}
