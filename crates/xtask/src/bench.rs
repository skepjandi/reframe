//! `cargo xtask bench`: runs the benchmark examples in release mode and prints a Markdown report.
//! The report holds the machine, the commit and the load, then one row per case with the median,
//! min and max over its samples. A case gets a budget status only when a roadmap budget measures
//! the same quantity; every other case says "no budget".

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::num::NonZeroUsize;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::error::XtaskError;

/// Name of the example in each suite package.
const EXAMPLE: &str = "bench";
/// A 1-minute load average above this share of the logical cores marks the run as busy.
const BUSY_FRACTION: f64 = 0.10;

/// A benchmark example package, run as
/// `cargo run --release -p <package> --example bench -- [--quick] [--case NAME]`.
struct Suite {
    package: &'static str,
    /// Case names the example accepts for `--case`. Kept in step with the example's `CASES`
    /// list; the example rejects any name missing from it, so drift fails the run.
    cases: &'static [&'static str],
    /// Environment variable the suite needs. When it is unset the suite is reported as not measured.
    requires_env: Option<&'static str>,
}

const SUITES: [Suite; 2] = [
    Suite {
        package: "reframe-render",
        cases: &[
            "frame-next-1080p",
            "frame-next-4k",
            "seek-random-1080p",
            "seek-random-4k",
            "layers-1",
            "layers-2",
            "layers-3",
            "layers-2-same-file",
            "layers-3-text",
            "preview-100",
            "preview-50",
            "preview-25",
            "export-1080p30",
            "export-4k30",
            "export-4k60",
            "open-20-files",
        ],
        requires_env: None,
    },
    Suite {
        package: "reframe-app",
        cases: &[
            "play-first-sound-1min",
            "play-first-sound-10min",
            "play-first-sound-60min",
            "edit-during-playback",
            "timeline-json-50",
            "timeline-json-500",
            "apply-2000-clips",
            "import-4k-file",
            "memory-20-files",
        ],
        requires_env: Some("QMAKE"),
    },
];

/// What a budget compares: the case's median sample, or one of its extras.
enum Measure {
    Median,
    Extra(&'static str),
}

/// A roadmap budget that one case measures, compared with its median or one of its extras.
struct Budget {
    case: &'static str,
    measure: Measure,
    at_least: bool,
    limit: f64,
    what: &'static str,
}

const BUDGETS: &[Budget] = &[
    Budget {
        case: "export-1080p30",
        measure: Measure::Extra("realtime_factor"),
        at_least: true,
        limit: 2.0,
        what: "roadmap: export 1080p30 hardware at least 2x real time (reference laptop)",
    },
    Budget {
        case: "export-4k60",
        measure: Measure::Extra("realtime_factor"),
        at_least: true,
        limit: 1.0,
        what: "roadmap: export 4K60 hardware at least 1x real time (reference laptop)",
    },
    Budget {
        case: "seek-random-1080p",
        measure: Measure::Median,
        at_least: false,
        limit: 100.0,
        what: "roadmap: scrub latency to first correct frame at most 100 ms (median random seek at 1080p from the source file, no proxy)",
    },
    Budget {
        case: "apply-2000-clips",
        measure: Measure::Median,
        at_least: false,
        limit: 5.0,
        what: "roadmap: one operation with its history entry at 2,000 clips at most 5 ms (median of the last 100 clip insertions)",
    },
];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Stats {
    median: f64,
    min: f64,
    max: f64,
}

#[derive(Debug, Clone)]
struct CaseResult {
    suite: &'static str,
    name: String,
    unit: String,
    samples: Vec<f64>,
    extra: BTreeMap<String, f64>,
    stats: Stats,
}

#[derive(Debug, PartialEq)]
enum Status {
    Met(f64),
    Missed(f64),
    NotMeasured(String),
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Met(value) => write!(f, "met ({value:.2})"),
            Self::Missed(value) => write!(f, "missed ({value:.2})"),
            Self::NotMeasured(reason) => write!(f, "not measured: {reason}"),
        }
    }
}

struct Environment {
    quick: bool,
    machine: Vec<String>,
    commit: String,
    uncommitted: Option<bool>,
    date: String,
    load_1min: Option<f64>,
    cores: Option<usize>,
}

/// Runs every suite that can run here, then prints the report to stdout and optionally writes
/// the raw JSON. Progress from cargo goes to stderr.
pub fn run(
    root: &Path,
    case: Option<&str>,
    quick: bool,
    json_path: Option<&Path>,
) -> Result<(), XtaskError> {
    let environment = environment(root, quick);
    let mut measured = Vec::new();
    let mut skipped = Vec::new();
    for suite in &SUITES {
        if case.is_some_and(|name| !suite.cases.contains(&name)) {
            continue;
        }
        if let Some(env) = suite
            .requires_env
            .filter(|env| std::env::var_os(env).is_none())
        {
            skipped.push(format!("{}: {env} is not set", suite.package));
            continue;
        }
        // A process for each case, so that no case starts with another's memory and open files.
        for name in suite
            .cases
            .iter()
            .filter(|name| case.is_none_or(|only| only == **name))
        {
            let text = run_case(root, suite, name, quick)?;
            measured.extend(parse_suite(suite.package, &text)?);
        }
    }
    if let Some(name) = case.filter(|name| !measured.iter().any(|result| result.name == *name)) {
        return Err(XtaskError::Bench(format!(
            "no measured case named `{name}`; not measured: {}",
            skipped.join("; ")
        )));
    }
    if let Some(path) = json_path {
        let text = serde_json::to_string_pretty(&json_report(&environment, &measured, &skipped))
            .map_err(|error| XtaskError::Bench(format!("cannot serialise the report: {error}")))?;
        std::fs::write(path, text).map_err(|source| XtaskError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }
    print!("{}", markdown(&environment, &measured, &skipped));
    Ok(())
}

fn run_case(root: &Path, suite: &Suite, case: &str, quick: bool) -> Result<String, XtaskError> {
    let mut args = vec![
        "run",
        "--release",
        "-p",
        suite.package,
        "--example",
        EXAMPLE,
        "--",
        "--case",
        case,
    ];
    if quick {
        args.push("--quick");
    }
    let command = format!("cargo {}", args.join(" "));
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    let output = Command::new(cargo)
        .args(&args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|source| XtaskError::CommandStart {
            command: command.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(XtaskError::CommandFailed {
            command,
            status: output.status.to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_suite(suite: &'static str, text: &str) -> Result<Vec<CaseResult>, XtaskError> {
    let report: Value = serde_json::from_str(text)
        .map_err(|error| bench_error(suite, format!("output is not JSON: {error}")))?;
    let cases = report
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| bench_error(suite, "output has no `cases` array"))?;
    cases.iter().map(|case| parse_case(suite, case)).collect()
}

fn parse_case(suite: &'static str, case: &Value) -> Result<CaseResult, XtaskError> {
    let name = text_field(suite, case, "name")?;
    let unit = text_field(suite, case, "unit")?;
    let samples = case
        .get("samples")
        .and_then(Value::as_array)
        .ok_or_else(|| bench_error(suite, format!("case `{name}` has no `samples` array")))?
        .iter()
        .map(|value| {
            value.as_f64().ok_or_else(|| {
                bench_error(suite, format!("case `{name}` has a non-numeric sample"))
            })
        })
        .collect::<Result<Vec<f64>, XtaskError>>()?;
    let stats = summarise(&samples)
        .ok_or_else(|| bench_error(suite, format!("case `{name}` has no samples")))?;
    let extra = case
        .get("extra")
        .and_then(Value::as_object)
        .ok_or_else(|| bench_error(suite, format!("case `{name}` has no `extra` object")))?
        .iter()
        .map(|(key, value)| {
            value
                .as_f64()
                .map(|number| (key.clone(), number))
                .ok_or_else(|| {
                    bench_error(suite, format!("case `{name}`: `{key}` is not a number"))
                })
        })
        .collect::<Result<BTreeMap<String, f64>, XtaskError>>()?;
    Ok(CaseResult {
        suite,
        name: name.to_owned(),
        unit: unit.to_owned(),
        samples,
        extra,
        stats,
    })
}

fn text_field<'a>(suite: &str, case: &'a Value, key: &str) -> Result<&'a str, XtaskError> {
    case.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| bench_error(suite, format!("a case has no `{key}` string")))
}

fn bench_error(suite: &str, message: impl fmt::Display) -> XtaskError {
    XtaskError::Bench(format!("{suite}: {message}"))
}

fn summarise(samples: &[f64]) -> Option<Stats> {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let min = *sorted.first()?;
    let max = *sorted.last()?;
    let mid = sorted.len() / 2;
    let median = if sorted.len() % 2 == 1 {
        *sorted.get(mid)?
    } else {
        (*sorted.get(mid - 1)? + *sorted.get(mid)?) / 2.0
    };
    Some(Stats { median, min, max })
}

fn budget_for(name: &str) -> Option<&'static Budget> {
    BUDGETS.iter().find(|budget| budget.case == name)
}

fn judge(budget: &Budget, case: &CaseResult) -> Status {
    let value = match budget.measure {
        Measure::Median => case.stats.median,
        Measure::Extra(key) => match case.extra.get(key).copied() {
            Some(value) => value,
            None => return Status::NotMeasured(format!("`{key}` is not in the case")),
        },
    };
    let met = if budget.at_least {
        value >= budget.limit
    } else {
        value <= budget.limit
    };
    if met {
        Status::Met(value)
    } else {
        Status::Missed(value)
    }
}

/// The budget text and the status text for one case, as shown in the report.
fn budget_columns(case: &CaseResult) -> (String, String) {
    match budget_for(&case.name) {
        None => ("-".to_owned(), "no budget".to_owned()),
        Some(budget) => (budget.what.to_owned(), judge(budget, case).to_string()),
    }
}

fn environment(root: &Path, quick: bool) -> Environment {
    let machine = if std::env::consts::OS == "macos" {
        capture(root, "system_profiler", &["SPHardwareDataType"])
            .map(|text| machine_lines(&text))
            .unwrap_or_default()
    } else {
        vec![format!(
            "{} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )]
    };
    Environment {
        quick,
        machine,
        commit: capture(root, "git", &["rev-parse", "--short", "HEAD"])
            .map(|text| text.trim().to_owned())
            .unwrap_or_else(|| "unknown".to_owned()),
        uncommitted: capture(root, "git", &["status", "--porcelain"])
            .map(|text| !text.trim().is_empty()),
        date: capture(root, "date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"])
            .map(|text| text.trim().to_owned())
            .unwrap_or_else(|| "unknown".to_owned()),
        load_1min: load_average(root),
        cores: std::thread::available_parallelism()
            .ok()
            .map(NonZeroUsize::get),
    }
}

fn capture(root: &Path, program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn load_average(root: &Path) -> Option<f64> {
    match capture(root, "sysctl", &["-n", "vm.loadavg"]) {
        Some(text) => text
            .split_whitespace()
            .find_map(|token| token.parse::<f64>().ok()),
        None => std::fs::read_to_string("/proc/loadavg")
            .ok()?
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok(),
    }
}

/// Keeps the hardware description and drops serial numbers and hardware identifiers.
fn machine_lines(report: &str) -> Vec<String> {
    report
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            !["serial", "uuid", "udid"]
                .iter()
                .any(|word| lower.contains(word))
        })
        .map(str::to_owned)
        .collect()
}

fn is_busy(load: f64, cores: usize) -> bool {
    load > BUSY_FRACTION * cores as f64
}

fn json_report(environment: &Environment, measured: &[CaseResult], skipped: &[String]) -> Value {
    let cases: Vec<Value> = measured
        .iter()
        .map(|case| {
            let (budget, status) = budget_columns(case);
            json!({
                "suite": case.suite,
                "name": case.name,
                "unit": case.unit,
                "samples": case.samples,
                "median": case.stats.median,
                "min": case.stats.min,
                "max": case.stats.max,
                "extra": case.extra,
                "budget": budget,
                "status": status,
            })
        })
        .collect();
    json!({
        "quick": environment.quick,
        "commit": environment.commit,
        "uncommitted_changes": environment.uncommitted,
        "date": environment.date,
        "load_1min": environment.load_1min,
        "cores": environment.cores,
        "machine": environment.machine,
        "cases": cases,
        "not_measured": skipped,
    })
}

fn markdown(environment: &Environment, measured: &[CaseResult], skipped: &[String]) -> String {
    let mode = if environment.quick {
        "quick (cases scaled down; budget status is informational)"
    } else {
        "full"
    };
    let uncommitted = match environment.uncommitted {
        Some(true) => "uncommitted changes present",
        Some(false) => "clean",
        None => "working tree state unknown",
    };
    let mut lines = vec![
        "# Reframe benchmarks".to_owned(),
        String::new(),
        format!("- Mode: {mode}"),
        format!("- Commit: {} ({uncommitted})", environment.commit),
        format!("- Run at: {}", environment.date),
        format!("- Load: {}", load_text(environment)),
        String::new(),
        "Reference machine (`system_profiler SPHardwareDataType`, serial and UUID lines removed):"
            .to_owned(),
        String::new(),
        "```text".to_owned(),
    ];
    if environment.machine.is_empty() {
        lines.push("(unavailable)".to_owned());
    } else {
        lines.extend(environment.machine.iter().cloned());
    }
    lines.push("```".to_owned());
    lines.push(String::new());
    if let (Some(load), Some(cores)) = (environment.load_1min, environment.cores)
        && is_busy(load, cores)
    {
        lines.push(format!(
            "> Warning: machine busy (1-minute load {load:.2} on {cores} cores, above {:.0}% of them). Numbers from this run are noisy.",
            BUSY_FRACTION * 100.0
        ));
        lines.push(String::new());
    }
    lines
        .push("| Case | Unit | Median | Min | Max | Runs | Budget | Status | Details |".to_owned());
    lines.push("|---|---|---|---|---|---|---|---|---|".to_owned());
    for case in measured {
        let (budget, status) = budget_columns(case);
        lines.push(format!(
            "| {} | {} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {} |",
            case.name,
            case.unit,
            case.stats.median,
            case.stats.min,
            case.stats.max,
            case.samples.len(),
            budget,
            status,
            details(case)
        ));
    }
    if !skipped.is_empty() {
        lines.push(String::new());
        lines.push("Not measured:".to_owned());
        lines.extend(skipped.iter().map(|reason| format!("- {reason}")));
    }
    lines.push(String::new());
    lines.join("\n")
}

fn load_text(environment: &Environment) -> String {
    match (environment.load_1min, environment.cores) {
        (Some(load), Some(cores)) => format!("1-minute {load:.2} on {cores} cores"),
        (Some(load), None) => format!("1-minute {load:.2}, core count unknown"),
        _ => "unknown".to_owned(),
    }
}

fn details(case: &CaseResult) -> String {
    if case.extra.is_empty() {
        "-".to_owned()
    } else {
        case.extra
            .iter()
            .map(|(key, value)| format!("{key}={value:.2}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(name: &str, samples: &[f64], extra: &[(&str, f64)]) -> CaseResult {
        CaseResult {
            suite: "reframe-render",
            name: name.to_owned(),
            unit: "s".to_owned(),
            samples: samples.to_vec(),
            extra: extra
                .iter()
                .map(|(key, value)| ((*key).to_owned(), *value))
                .collect(),
            stats: summarise(samples).expect("test samples are not empty"),
        }
    }

    #[test]
    fn summarise_uses_middle_value_and_min_max() {
        assert_eq!(
            summarise(&[3.0, 1.0, 2.0]),
            Some(Stats {
                median: 2.0,
                min: 1.0,
                max: 3.0
            })
        );
        assert_eq!(
            summarise(&[4.0, 1.0, 3.0, 2.0]).map(|s| s.median),
            Some(2.5)
        );
        assert_eq!(summarise(&[]), None);
    }

    #[test]
    fn parse_reads_samples_and_extras() {
        let text = r#"{"cases":[{"name":"export-1080p30","unit":"s","samples":[1.0,2.0],"extra":{"realtime_factor":2.5}}]}"#;
        let cases = parse_suite("reframe-render", text).expect("valid report");
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].stats.median, 1.5);
        assert_eq!(cases[0].extra.get("realtime_factor"), Some(&2.5));
    }

    #[test]
    fn parse_rejects_case_without_samples() {
        let text = r#"{"cases":[{"name":"x","unit":"ms","samples":[],"extra":{}}]}"#;
        assert!(parse_suite("reframe-render", text).is_err());
    }

    #[test]
    fn export_budget_is_met_missed_or_not_measured() {
        let budget = budget_for("export-1080p30").expect("export budget");
        assert_eq!(
            judge(
                budget,
                &case("export-1080p30", &[10.0], &[("realtime_factor", 2.5)])
            ),
            Status::Met(2.5)
        );
        assert_eq!(
            judge(
                budget,
                &case("export-1080p30", &[10.0], &[("realtime_factor", 1.5)])
            ),
            Status::Missed(1.5)
        );
        assert!(matches!(
            judge(budget, &case("export-1080p30", &[10.0], &[])),
            Status::NotMeasured(_)
        ));
    }

    #[test]
    fn median_budgets_compare_the_case_median() {
        let scrub = budget_for("seek-random-1080p").expect("scrub budget");
        assert_eq!(
            judge(scrub, &case("seek-random-1080p", &[40.0, 50.0, 60.0], &[])),
            Status::Met(50.0)
        );
        assert_eq!(
            judge(
                scrub,
                &case("seek-random-1080p", &[150.0, 160.0, 170.0], &[])
            ),
            Status::Missed(160.0)
        );
        let apply = budget_for("apply-2000-clips").expect("apply budget");
        assert_eq!(
            judge(apply, &case("apply-2000-clips", &[4.0, 5.0, 6.0], &[])),
            Status::Met(5.0)
        );
    }

    #[test]
    fn cases_without_a_matching_budget_get_no_budget() {
        let (budget, status) = budget_columns(&case("preview-100", &[1.0], &[]));
        assert_eq!(budget, "-");
        assert_eq!(status, "no budget");
    }

    #[test]
    fn machine_lines_drop_serial_and_uuid() {
        let text = "Hardware:\n\n    Hardware Overview:\n\n      Model Name: MacBook Pro\n      Model Identifier: Mac16,1\n      Chip: Apple M4 Pro\n      Serial Number (system): ABC123\n      Hardware UUID: 1234-5678\n      Provisioning UDID: 9999\n";
        assert_eq!(
            machine_lines(text),
            vec![
                "Hardware:",
                "Hardware Overview:",
                "Model Name: MacBook Pro",
                "Model Identifier: Mac16,1",
                "Chip: Apple M4 Pro",
            ]
        );
    }

    #[test]
    fn busy_means_load_above_ten_percent_of_cores() {
        assert!(is_busy(1.5, 10));
        assert!(!is_busy(0.5, 10));
    }
}
