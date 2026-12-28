use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use rhizome::{
    index, jsonl,
    lock::{FileLock, LockMode},
    output::{Envelope, ExitCode, OutputMode},
    ui::{self, Style},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Parser)]
#[command(name = "sd", about = "Git-native issue tracker with dependency triage")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true)]
    robot: bool,
    #[arg(long, global = true, value_name = "MODE")]
    format: Option<String>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Init,
    Create {
        #[arg(long)]
        title: String,
        #[arg(long, default_value = "task", value_parser = ["task", "bug", "feature", "epic"])]
        issue_type: String,
        #[arg(long, default_value_t=2, value_parser=clap::value_parser!(u8).range(0..=4))]
        priority: u8,
        #[arg(long = "labels", alias = "label")]
        labels: Vec<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        assignee: Option<String>,
    },
    List {
        #[arg(long, value_enum)]
        status: Option<Status>,
        #[arg(long = "label")]
        label: Option<String>,
        #[arg(long)]
        ready: bool,
    },
    Show {
        id: String,
    },
    Update {
        id: String,
        #[arg(long, value_enum)]
        status: Option<Status>,
        #[arg(long, value_parser=clap::value_parser!(u8).range(0..=4))]
        priority: Option<u8>,
    },
    Close {
        id: String,
    },
    Dep {
        #[command(subcommand)]
        command: DepCommand,
    },
    Label {
        #[command(subcommand)]
        command: LabelCommand,
    },
    Triage,
    Graph,
}
#[derive(Subcommand)]
enum DepCommand {
    Add {
        id: String,
        blocked_by_id: String,
    },
    #[command(alias = "remove")]
    Rm {
        id: String,
        blocked_by_id: String,
    },
}
#[derive(Subcommand)]
enum LabelCommand {
    Add {
        id: String,
        label: String,
    },
    #[command(alias = "remove")]
    Rm {
        id: String,
        label: String,
    },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, ValueEnum, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Open,
    InProgress,
    Closed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issue {
    id: String,
    title: String,
    status: Status,
    priority: u8,
    #[serde(rename = "type", default = "default_type")]
    issue_type: String,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "updatedAt")]
    updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    closed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assignee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    close_reason: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    labels: BTreeSet<String>,
    #[serde(
        rename = "blockedBy",
        default,
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    dependencies: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    blocks: BTreeSet<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}
fn default_type() -> String {
    "task".into()
}
#[derive(Serialize)]
struct GraphSummary {
    issues: usize,
    open: usize,
    closed: usize,
    edges: usize,
    critical_path: usize,
    ready: Vec<String>,
}
#[derive(Serialize)]
struct TriageItem {
    issue: Issue,
    downstream_dependents: usize,
}

#[tokio::main]
async fn main() -> Result<()> {
    let output_mode = match OutputMode::for_stdout(std::env::args().skip(1)) {
        Ok(mode) => mode,
        Err(message) => {
            eprintln!("error: {message}");
            std::process::exit(ExitCode::Usage as i32)
        }
    };
    let cli = Cli::parse();
    let _parsed_output_options = (&cli.json, &cli.robot, &cli.format);
    match run(cli.command).await {
        Ok(data) => {
            match output_mode {
                OutputMode::Json => println!("{}", Envelope::success(data).to_json()?),
                OutputMode::Robot => print_data(&data),
                OutputMode::Human | OutputMode::Toon => print_data_human(&data),
            }
            Ok(())
        }
        Err(e) => {
            if matches!(output_mode, OutputMode::Json) {
                println!(
                    "{}",
                    Envelope::<serde_json::Value>::failure("error", format!("{e:#}")).to_json()?
                );
            } else {
                eprintln!(
                    "{}",
                    ui::diagnostic(
                        ui::DiagnosticLevel::Error,
                        &format!("{e:#}"),
                        Style::for_stdout()
                    )
                );
            }
            std::process::exit(ExitCode::General as i32)
        }
    }
}
async fn run(cmd: Command) -> Result<serde_json::Value> {
    match cmd {
        Command::Init => {
            fs::create_dir_all(".seeds")?;
            let p = Path::new(".gitignore");
            let old = fs::read_to_string(p).unwrap_or_default();
            if !old.lines().any(|x| x.trim() == ".seeds/index.db*") {
                let mut s = old;
                if !s.is_empty() && !s.ends_with('\n') {
                    s.push('\n')
                }
                s.push_str(".seeds/index.db*\n");
                fs::write(p, s)?;
            }
            if !Path::new(DATA).exists() {
                jsonl::atomic_write(DATA, b"")?;
            }
            refresh().await?;
            Ok(serde_json::json!({"initialized":true,"path":DATA}))
        }
        Command::Create {
            title,
            issue_type,
            priority,
            labels,
            description,
            assignee,
        } => {
            mutate(|issues| {
                let id = next_id(issues);
                let now = chrono_like_now();
                let issue = Issue {
                    id: id.clone(),
                    title,
                    status: Status::Open,
                    priority,
                    issue_type,
                    created_at: now.clone(),
                    updated_at: now,
                    closed_at: None,
                    assignee,
                    description,
                    close_reason: None,
                    labels: labels.into_iter().collect(),
                    dependencies: BTreeSet::new(),
                    blocks: BTreeSet::new(),
                    extra: BTreeMap::new(),
                };
                issues.push(issue.clone());
                Ok(serde_json::to_value(issue)?)
            })
            .await
        }
        Command::List {
            status,
            label,
            ready,
        } => {
            let issues = load()?;
            let out: Vec<_> = issues
                .iter()
                .filter(|i| status.is_none_or(|s| i.status == s))
                .filter(|i| label.as_ref().is_none_or(|l| i.labels.contains(l)))
                .filter(|i| !ready || is_ready(i, &issues))
                .cloned()
                .collect();
            Ok(serde_json::to_value(out)?)
        }
        Command::Show { id } => {
            let issues = load()?;
            Ok(serde_json::to_value(ensure(&issues, &id)?)?)
        }
        Command::Update {
            id,
            status,
            priority,
        } => {
            mutate(|v| {
                let i = ensure_mut(v, &id)?;
                if let Some(s) = status {
                    i.status = s
                }
                if let Some(p) = priority {
                    i.priority = p
                }
                i.updated_at = chrono_like_now();
                Ok(serde_json::to_value(i.clone())?)
            })
            .await
        }
        Command::Close { id } => {
            mutate(|v| {
                let i = ensure_mut(v, &id)?;
                i.status = Status::Closed;
                i.closed_at = Some(chrono_like_now());
                i.updated_at = chrono_like_now();
                Ok(serde_json::to_value(i.clone())?)
            })
            .await
        }
        Command::Dep { command } => {
            mutate(|v| {
                match command {
                    DepCommand::Add { id, blocked_by_id } => {
                        ensure(v, &id)?;
                        ensure(v, &blocked_by_id)?;
                        if id == blocked_by_id {
                            bail!("dependency cycle")
                        };
                        ensure_mut(v, &id)?
                            .dependencies
                            .insert(blocked_by_id.clone());
                        let now = chrono_like_now();
                        let blocked = ensure_mut(v, &blocked_by_id)?;
                        blocked.blocks.insert(id.clone());
                        blocked.updated_at = now.clone();
                        ensure_mut(v, &id)?.updated_at = now;
                        if has_cycle(v) {
                            ensure_mut(v, &id)?.dependencies.remove(&blocked_by_id);
                            let blocked = ensure_mut(v, &blocked_by_id)?;
                            blocked.blocks.remove(&id);
                            bail!("dependency cycle")
                        }
                    }
                    DepCommand::Rm { id, blocked_by_id } => {
                        ensure_mut(v, &id)?.dependencies.remove(&blocked_by_id);
                        let now = chrono_like_now();
                        let blocked = ensure_mut(v, &blocked_by_id)?;
                        blocked.blocks.remove(&id);
                        blocked.updated_at = now.clone();
                        ensure_mut(v, &id)?.updated_at = now;
                    }
                }
                Ok(serde_json::json!({"issues":v}))
            })
            .await
        }
        Command::Label { command } => {
            mutate(|v| {
                match command {
                    LabelCommand::Add { id, label } => {
                        let issue = ensure_mut(v, &id)?;
                        issue.labels.insert(label);
                        issue.updated_at = chrono_like_now();
                    }
                    LabelCommand::Rm { id, label } => {
                        let issue = ensure_mut(v, &id)?;
                        issue.labels.remove(&label);
                        issue.updated_at = chrono_like_now();
                    }
                }
                Ok(serde_json::json!({"issues":v}))
            })
            .await
        }
        Command::Triage => {
            let v = load()?;
            let mut out: Vec<_> = v
                .iter()
                .filter(|i| i.status != Status::Closed && is_ready(i, &v))
                .map(|i| TriageItem {
                    issue: i.clone(),
                    downstream_dependents: dependents(i, &v),
                })
                .collect();
            out.sort_by_key(|x| {
                (
                    x.issue.priority,
                    std::cmp::Reverse(x.downstream_dependents),
                    x.issue.id.clone(),
                )
            });
            Ok(serde_json::to_value(out)?)
        }
        Command::Graph => {
            let v = load()?;
            let ready: Vec<_> = v
                .iter()
                .filter(|i| i.status != Status::Closed && is_ready(i, &v))
                .map(|i| i.id.clone())
                .collect();
            let edges = v.iter().map(|i| i.dependencies.len()).sum();
            Ok(serde_json::to_value(GraphSummary {
                issues: v.len(),
                open: v.iter().filter(|i| i.status != Status::Closed).count(),
                closed: v.iter().filter(|i| i.status == Status::Closed).count(),
                edges,
                critical_path: critical_path(&v),
                ready,
            })?)
        }
    }
}
const DATA: &str = ".seeds/issues.jsonl";
fn chrono_like_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
fn load() -> Result<Vec<Issue>> {
    if !Path::new(DATA).exists() {
        return Ok(vec![]);
    }
    let mut r = jsonl::open_jsonl(DATA)?;
    let mut v = vec![];
    while let Some(i) = r.read_next::<Issue>()? {
        v.push(i)
    }
    Ok(v)
}
async fn mutate(
    f: impl FnOnce(&mut Vec<Issue>) -> Result<serde_json::Value>,
) -> Result<serde_json::Value> {
    fs::create_dir_all(".seeds")?;
    let _lock = FileLock::acquire(".seeds/lock", LockMode::Exclusive, Duration::from_secs(5))?;
    let mut v = load()?;
    let out = f(&mut v)?;
    jsonl::atomic_write_jsonl(DATA, &v)?;
    refresh().await?;
    Ok(out)
}
async fn refresh() -> Result<()> {
    fs::create_dir_all(".seeds")?;
    let rows = load()?
        .iter()
        .map(|issue| {
            Ok(index::SourceRecord {
                id: issue.id.clone(),
                content: serde_json::to_string(issue)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let source = ".seeds/index.db.source.jsonl";
    jsonl::atomic_write_jsonl(source, &rows)?;
    let _db = index::rebuild(
        ".seeds/index.db",
        &[index::Source {
            path: PathBuf::from(source),
        }],
    )
    .await
    .context("rebuilding Turso index")?;
    Ok(())
}
fn ensure<'a>(v: &'a [Issue], id: &str) -> Result<&'a Issue> {
    v.iter()
        .find(|i| i.id == id)
        .with_context(|| format!("issue not found: {id}"))
}
fn ensure_mut<'a>(v: &'a mut [Issue], id: &str) -> Result<&'a mut Issue> {
    v.iter_mut()
        .find(|i| i.id == id)
        .with_context(|| format!("issue not found: {id}"))
}
fn next_id(v: &[Issue]) -> String {
    let n = v
        .iter()
        .filter_map(|i| i.id.strip_prefix("sd-")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    format!("sd-{n:04}")
}
fn is_ready(i: &Issue, v: &[Issue]) -> bool {
    i.dependencies.iter().all(|d| {
        v.iter()
            .find(|x| &x.id == d)
            .is_none_or(|x| x.status == Status::Closed)
    })
}
fn has_cycle(v: &[Issue]) -> bool {
    fn visit(
        id: &str,
        v: &[Issue],
        gray: &mut HashSet<String>,
        black: &mut HashSet<String>,
    ) -> bool {
        if black.contains(id) {
            return false;
        }
        if !gray.insert(id.to_owned()) {
            return true;
        }
        if let Some(i) = v.iter().find(|x| x.id == id) {
            for d in &i.dependencies {
                if visit(d, v, gray, black) {
                    return true;
                }
            }
        }
        gray.remove(id);
        black.insert(id.to_owned());
        false
    }
    let (mut g, mut b) = (HashSet::new(), HashSet::new());
    v.iter().any(|i| visit(&i.id, v, &mut g, &mut b))
}
fn dependents(i: &Issue, v: &[Issue]) -> usize {
    let mut seen = HashSet::new();
    let mut stack = vec![i.id.clone()];
    while let Some(id) = stack.pop() {
        for x in v.iter().filter(|x| x.dependencies.contains(&id)) {
            if seen.insert(x.id.clone()) {
                stack.push(x.id.clone())
            }
        }
    }
    seen.len()
}
fn critical_path(v: &[Issue]) -> usize {
    fn depth(i: &Issue, v: &[Issue], memo: &mut HashMap<String, usize>) -> usize {
        if let Some(n) = memo.get(&i.id) {
            return *n;
        }
        let d = 1 + i
            .dependencies
            .iter()
            .filter_map(|id| v.iter().find(|x| &x.id == id))
            .map(|x| depth(x, v, memo))
            .max()
            .unwrap_or(0);
        memo.insert(i.id.clone(), d);
        d
    }
    let mut m = HashMap::new();
    v.iter().map(|i| depth(i, v, &mut m)).max().unwrap_or(0)
}
fn print_data(v: &serde_json::Value) {
    if let Some(a) = v.as_array() {
        for i in a {
            println!("{}", serde_json::to_string(i).unwrap_or_default())
        }
    } else {
        println!("{}", serde_json::to_string_pretty(v).unwrap_or_default())
    }
}

fn print_data_human(value: &serde_json::Value) {
    if let Some(items) = value.as_array() {
        let rows: Vec<Vec<String>> = items
            .iter()
            .map(|item| {
                ["id", "title", "status", "priority", "type"]
                    .iter()
                    .map(|key| item.get(key).map_or_else(String::new, value_to_string))
                    .collect()
            })
            .collect();
        println!(
            "{}",
            ui::table(&["ID", "Title", "Status", "Priority", "Type"], &rows)
        );
    } else if let Some(object) = value.as_object() {
        let fields: Vec<(String, String)> = object
            .iter()
            .map(|(key, value)| (key.clone(), value_to_string(value)))
            .collect();
        let fields: Vec<(&str, &str)> = fields
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        println!("{}", ui::sections(&[("", &fields)]));
    } else {
        println!("{}", value);
    }
}

fn value_to_string(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upstream_issue_jsonl_round_trips_schema_fields() {
        let upstream_line = include_str!("../tests/fixtures/upstream-issue.jsonl").trim();
        let upstream: Issue = serde_json::from_str(upstream_line).unwrap();
        let round_trip = serde_json::to_value(upstream).unwrap();
        assert_eq!(
            round_trip,
            serde_json::from_str::<serde_json::Value>(upstream_line).unwrap()
        );

        let line = r#"{"id":"seeds-0tk","title":"Build infra","status":"closed","type":"task","priority":1,"createdAt":"2026-02-23T07:23:51.70417-08:00","updatedAt":"2026-02-23T07:28:04.077946-08:00","assignee":"maintainer","description":"fixture","closeReason":"done","closedAt":"2026-02-23T07:28:04.077946-08:00","labels":["infra"],"blockedBy":["seeds-a"],"blocks":["seeds-b"],"extensions":{"owner":"warren"}}"#;
        let issue: Issue = serde_json::from_str(line).unwrap();
        let encoded = serde_json::to_value(issue).unwrap();
        let expected: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(encoded, expected);
    }

    fn issue(id: &str, deps: &[&str], status: Status) -> Issue {
        Issue {
            id: id.into(),
            title: id.into(),
            status,
            priority: 2,
            issue_type: default_type(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            closed_at: None,
            assignee: None,
            description: None,
            close_reason: None,
            labels: BTreeSet::new(),
            dependencies: deps.iter().map(|s| s.to_string()).collect(),
            blocks: BTreeSet::new(),
            extra: BTreeMap::new(),
        }
    }
    #[test]
    fn readiness_follows_open_dependencies() {
        let v = vec![
            issue("sd-1", &[], Status::Open),
            issue("sd-2", &["sd-1"], Status::Open),
        ];
        assert!(is_ready(&v[0], &v));
        assert!(!is_ready(&v[1], &v));
    }
    #[test]
    fn cycle_detector_finds_cycles() {
        let v = vec![
            issue("sd-1", &["sd-2"], Status::Open),
            issue("sd-2", &["sd-1"], Status::Open),
        ];
        assert!(has_cycle(&v));
    }
    #[test]
    fn downstream_impact_is_transitive() {
        let v = vec![
            issue("sd-1", &[], Status::Open),
            issue("sd-2", &["sd-1"], Status::Open),
            issue("sd-3", &["sd-2"], Status::Open),
        ];
        assert_eq!(dependents(&v[0], &v), 2);
        assert_eq!(critical_path(&v), 3);
    }
}
