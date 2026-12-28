use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use rhizome::{
    index, jsonl,
    lock::{FileLock, LockMode},
    output::Envelope,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Parser)]
#[command(name = "sd", about = "Git-native issue tracker with dependency triage")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Init,
    Create {
        title: String,
        #[arg(long, default_value_t=2, value_parser=clap::value_parser!(u8).range(0..=4))]
        priority: u8,
        #[arg(long = "label")]
        labels: Vec<String>,
        #[arg(long)]
        parent: Option<String>,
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
    Add { id: String, blocked_by_id: String },
    Rm { id: String, blocked_by_id: String },
}
#[derive(Subcommand)]
enum LabelCommand {
    Add { id: String, label: String },
    Rm { id: String, label: String },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, ValueEnum, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Open,
    InProgress,
    Closed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Issue {
    id: String,
    title: String,
    status: Status,
    priority: u8,
    #[serde(default)]
    labels: BTreeSet<String>,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    dependencies: BTreeSet<String>,
    created_at: u64,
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
    let cli = Cli::parse();
    match run(cli.command).await {
        Ok(data) => {
            if cli.json {
                println!("{}", Envelope::success(data).to_json()?);
            } else {
                print_data(&data);
            }
            Ok(())
        }
        Err(e) => {
            if cli.json {
                println!(
                    "{}",
                    Envelope::<serde_json::Value>::failure("error", format!("{e:#}")).to_json()?
                );
            } else {
                eprintln!("error: {e:#}");
            }
            std::process::exit(1)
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
            priority,
            labels,
            parent,
        } => {
            mutate(|issues| {
                if let Some(p) = &parent {
                    ensure(issues, p)?;
                }
                let id = next_id(issues);
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_secs();
                let issue = Issue {
                    id: id.clone(),
                    title,
                    status: Status::Open,
                    priority,
                    labels: labels.into_iter().collect(),
                    parent,
                    dependencies: BTreeSet::new(),
                    created_at: now,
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
                Ok(serde_json::to_value(i.clone())?)
            })
            .await
        }
        Command::Close { id } => {
            mutate(|v| {
                let i = ensure_mut(v, &id)?;
                i.status = Status::Closed;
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
                        if has_cycle(v) {
                            ensure_mut(v, &id)?.dependencies.remove(&blocked_by_id);
                            bail!("dependency cycle")
                        }
                    }
                    DepCommand::Rm { id, blocked_by_id } => {
                        ensure_mut(v, &id)?.dependencies.remove(&blocked_by_id);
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
                        ensure_mut(v, &id)?.labels.insert(label);
                    }
                    LabelCommand::Rm { id, label } => {
                        ensure_mut(v, &id)?.labels.remove(&label);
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
    let _db = index::rebuild(
        ".seeds/index.db",
        &[index::Source {
            path: PathBuf::from(DATA),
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

#[cfg(test)]
mod tests {
    use super::*;
    fn issue(id: &str, deps: &[&str], status: Status) -> Issue {
        Issue {
            id: id.into(),
            title: id.into(),
            status,
            priority: 2,
            labels: BTreeSet::new(),
            parent: None,
            dependencies: deps.iter().map(|s| s.to_string()).collect(),
            created_at: 0,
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
