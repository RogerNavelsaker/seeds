use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use rhizome::{
    completions::{self, CompletionShell},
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
#[command(
    name = "seeds",
    about = "Git-native issue tracker with dependency triage"
)]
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
    Triage {
        #[arg(long)]
        limit: Option<usize>,
    },
    Graph {
        #[arg(long)]
        dot: bool,
        #[arg(long)]
        open_only: bool,
        #[arg(long)]
        critical_path: bool,
        #[arg(long)]
        bottlenecks: bool,
    },
    Doctor,
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}
#[derive(Clone, Copy, Debug, ValueEnum)]
enum Shell {
    Bash,
    Zsh,
    Fish,
    Nushell,
    #[value(name = "powershell")]
    Pwsh,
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
struct TriageItem {
    id: String,
    title: String,
    status: Status,
    priority: u8,
    pagerank: f64,
    betweenness: f64,
    #[serde(rename = "criticalPathLength")]
    critical_path_length: usize,
    score: f64,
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
    if let Command::Completions { shell } = &cli.command {
        let shell = match *shell {
            Shell::Bash => CompletionShell::Bash,
            Shell::Zsh => CompletionShell::Zsh,
            Shell::Fish => CompletionShell::Fish,
            Shell::Nushell => CompletionShell::Nushell,
            Shell::Pwsh => CompletionShell::PowerShell,
        };
        let mut command = Cli::command();
        let mut output = Vec::new();
        completions::generate_completions(&mut command, shell, &mut output);
        std::io::Write::write_all(&mut std::io::stdout().lock(), &output)?;
        return Ok(());
    }
    match run(cli.command, matches!(output_mode, OutputMode::Json)).await {
        Ok(data) => {
            match output_mode {
                OutputMode::Json => println!("{}", Envelope::success(data).to_json()?),
                OutputMode::Robot => print_data(&data),
                OutputMode::Toon => println!("{}", Envelope::success(data).to_toon()?),
                OutputMode::Human => print_data_human(&data),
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
async fn run(cmd: Command, json_mode: bool) -> Result<serde_json::Value> {
    let root = store_root()?;
    let _cwd = std::env::current_dir()?;
    std::env::set_current_dir(root)?;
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
            let issues = load_indexed().await?;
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
            let issues = load_indexed().await?;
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
        Command::Triage { limit } => {
            let v = load_indexed().await?;
            let open: Vec<_> = v
                .iter()
                .filter(|i| i.status != Status::Closed)
                .cloned()
                .collect();
            let metrics = graph_metrics(&open);
            let closed: HashSet<_> = v
                .iter()
                .filter(|i| i.status == Status::Closed)
                .map(|i| i.id.as_str())
                .collect();
            let mut out: Vec<_> = open
                .iter()
                .filter(|i| i.dependencies.iter().all(|d| closed.contains(d.as_str())))
                .map(|i| {
                    let (pagerank, betweenness, critical_path_length, score) =
                        metrics.get(&i.id).copied().unwrap_or_default();
                    TriageItem {
                        id: i.id.clone(),
                        title: i.title.clone(),
                        status: i.status,
                        priority: i.priority,
                        pagerank,
                        betweenness,
                        critical_path_length,
                        score,
                    }
                })
                .collect();
            out.sort_by(|a, b| {
                b.score
                    .total_cmp(&a.score)
                    .then(a.priority.cmp(&b.priority))
                    .then(a.id.cmp(&b.id))
            });
            if let Some(limit) = limit.filter(|n| *n > 0) {
                out.truncate(limit);
            }
            Ok(serde_json::to_value(out)?)
        }
        Command::Graph {
            dot,
            open_only,
            critical_path: show_critical_path,
            bottlenecks,
        } => {
            let v = load_indexed().await?;
            let v: Vec<_> = v
                .into_iter()
                .filter(|i| !open_only || i.status != Status::Closed)
                .collect();
            if dot && !json_mode {
                let mut out = String::from(
                    "digraph G {\n  node [shape=box, style=rounded, fontname=\"sans-serif\"];\n  edge [fontname=\"sans-serif\"];\n  rankdir=LR;\n",
                );
                let ids: HashSet<_> = v.iter().map(|i| i.id.as_str()).collect();
                for i in &v {
                    let color = if i.status == Status::Closed {
                        "gray"
                    } else {
                        "black"
                    };
                    out.push_str(&format!(
                        "  \"{}\" [label=\"{}\\n{}\", color=\"{}\", fontcolor=\"{}\"];\n",
                        i.id,
                        i.id,
                        i.title.replace('"', "\\\""),
                        color,
                        color
                    ));
                }
                for i in &v {
                    for target in &i.blocks {
                        if ids.contains(target.as_str()) {
                            out.push_str(&format!("  \"{}\" -> \"{}\";\n", i.id, target));
                        }
                    }
                }
                out.push_str("}\n");
                return Ok(serde_json::json!({"dot":out}));
            }
            if show_critical_path || bottlenecks {
                let metrics = graph_metrics(&v);
                let mut ranked: Vec<_> = v.iter().map(|i| { let (_, b, cp, score) = metrics.get(&i.id).copied().unwrap_or_default(); serde_json::json!({"id":i.id,"title":i.title,"status":i.status,"betweenness":b,"criticalPathLength":cp,"score":score}) }).collect();
                if bottlenecks {
                    ranked.sort_by(|a, b| {
                        b["betweenness"]
                            .as_f64()
                            .unwrap_or(0.0)
                            .total_cmp(&a["betweenness"].as_f64().unwrap_or(0.0))
                    });
                    ranked.retain(|i| i["betweenness"].as_f64().unwrap_or(0.0) > 0.0);
                    ranked.truncate(10);
                } else {
                    ranked.sort_by(|a, b| {
                        b["criticalPathLength"]
                            .as_u64()
                            .unwrap_or(0)
                            .cmp(&a["criticalPathLength"].as_u64().unwrap_or(0))
                    });
                    ranked.truncate(1);
                }
                return Ok(serde_json::json!({"issues":ranked}));
            }
            let nodes: Vec<_> = v
                .iter()
                .map(|i| serde_json::json!({"id":i.id,"title":i.title,"status":i.status}))
                .collect();
            let ids: HashSet<_> = v.iter().map(|i| i.id.as_str()).collect();
            let edges: Vec<_> = v
                .iter()
                .flat_map(|i| {
                    i.blocks
                        .iter()
                        .filter(|b| ids.contains(b.as_str()))
                        .map(move |b| serde_json::json!({"source":i.id,"target":b}))
                })
                .collect();
            Ok(serde_json::json!({"nodes":nodes,"edges":edges}))
        }
        Command::Doctor => {
            let source = index::Source {
                path: PathBuf::from(".seeds/index.db.source.jsonl"),
            };
            let report =
                rhizome::doctor::doctor(".seeds", ".seeds/lock", ".seeds/index.db", &[source], 1)
                    .await?;
            Ok(serde_json::json!({
                "storeRootExists": report.store_root_exists,
                "lockWritable": report.lock_writable,
                "indexFresh": report.index_fresh,
                "schemaVersion": report.schema_version,
            }))
        }
        Command::Completions { .. } => unreachable!("handled before run"),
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
async fn load_indexed() -> Result<Vec<Issue>> {
    let path = Path::new(".seeds/index.db");
    if !path.exists() {
        return load();
    }
    let db = turso::Builder::new_local(path.to_string_lossy().as_ref())
        .build()
        .await?;
    let conn = db.connect()?;
    let mut records = conn.query("SELECT content FROM records", ()).await?;
    let mut issues = Vec::new();
    while let Some(row) = records.next().await? {
        issues.push(serde_json::from_str(&row.get::<String>(0)?)?);
    }
    Ok(issues)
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
    let source_bytes = serde_json::to_vec(&rows)?;
    if fs::read(source).ok().as_deref() != Some(source_bytes.as_slice()) {
        jsonl::atomic_write_jsonl(source, &rows)?;
    }
    let (db, _) = index::rebuild_if_changed_with_schema_version(
        ".seeds/index.db",
        &[index::Source {
            path: PathBuf::from(source),
        }],
        1,
    )
    .await
    .context("rebuilding Turso index")?;
    drop(db);
    Ok(())
}

fn store_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    Ok(rhizome::StoreRef::discover(&cwd, "seeds", ".seeds")
        .map(|store| store.root)
        .unwrap_or(cwd))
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
fn graph_metrics(issues: &[Issue]) -> HashMap<String, (f64, f64, usize, f64)> {
    let n = issues.len();
    if n == 0 {
        return HashMap::new();
    }
    let by_id: HashMap<_, _> = issues
        .iter()
        .enumerate()
        .map(|(i, issue)| (issue.id.as_str(), i))
        .collect();
    let mut blocks = vec![Vec::new(); n];
    let mut blocked_by = vec![Vec::new(); n];
    for (i, issue) in issues.iter().enumerate() {
        for id in &issue.blocks {
            if let Some(&j) = by_id.get(id.as_str()) {
                blocks[i].push(j);
                blocked_by[j].push(i);
            }
        }
    }
    let mut rank = vec![1.0 / n as f64; n];
    for _ in 0..50 {
        let mut next = vec![0.15 / n as f64; n];
        for i in 0..n {
            for &dep in &blocks[i] {
                if !blocked_by[dep].is_empty() {
                    next[i] += 0.85 * rank[dep] / blocked_by[dep].len() as f64;
                }
            }
        }
        rank = next;
    }
    let mut between = vec![0.0; n];
    for source in 0..n {
        let mut stack = Vec::new();
        let mut predecessors = vec![Vec::new(); n];
        let mut sigma = vec![0.0f64; n];
        let mut dist = vec![-1isize; n];
        sigma[source] = 1.0;
        dist[source] = 0;
        let mut queue = std::collections::VecDeque::from([source]);
        while let Some(v) = queue.pop_front() {
            stack.push(v);
            for &w in &blocks[v] {
                if dist[w] == -1 {
                    queue.push_back(w);
                    dist[w] = dist[v] + 1;
                }
                if dist[w] == dist[v] + 1 {
                    sigma[w] += sigma[v];
                    predecessors[w].push(v);
                }
            }
        }
        let mut delta = vec![0.0; n];
        while let Some(w) = stack.pop() {
            for &v in &predecessors[w] {
                delta[v] += (sigma[v] / sigma[w].max(1.0)) * (1.0 + delta[w]);
            }
            if w != source {
                between[w] += delta[w];
            }
        }
    }
    let norm = if n > 2 {
        ((n - 1) * (n - 2)) as f64
    } else {
        1.0
    };
    for b in &mut between {
        *b /= norm;
    }
    fn cp(
        i: usize,
        blocks: &[Vec<usize>],
        memo: &mut [Option<usize>],
        visiting: &mut [bool],
    ) -> usize {
        if let Some(v) = memo[i] {
            return v;
        }
        if visiting[i] {
            return 0;
        }
        visiting[i] = true;
        let child = blocks[i]
            .iter()
            .map(|&j| cp(j, blocks, memo, visiting))
            .max()
            .unwrap_or(0);
        visiting[i] = false;
        let result = if blocks[i].is_empty() { 0 } else { child + 1 };
        memo[i] = Some(result);
        result
    }
    let mut paths = vec![None; n];
    let mut visiting = vec![false; n];
    let cp: Vec<_> = (0..n)
        .map(|i| cp(i, &blocks, &mut paths, &mut visiting))
        .collect();
    let max_cp = cp.iter().copied().max().unwrap_or(0).max(1) as f64;
    let max_pr = rank.iter().copied().fold(0.0f64, f64::max);
    let min_pr = rank.iter().copied().fold(f64::INFINITY, f64::min);
    let (base_pr, range_pr) = if max_pr > min_pr {
        (min_pr, max_pr - min_pr)
    } else {
        (0.0, max_pr.max(1.0))
    };
    let max_b = between.iter().copied().fold(0.0f64, f64::max).max(1.0);
    issues
        .iter()
        .enumerate()
        .map(|(i, issue)| {
            let score = 0.5 * (rank[i] - base_pr) / range_pr
                + 0.3 * between[i] / max_b
                + 0.2 * cp[i] as f64 / max_cp;
            (issue.id.clone(), (rank[i], between[i], cp[i], score))
        })
        .collect()
}
fn print_data(v: &serde_json::Value) {
    if let Some(dot) = v.get("dot").and_then(serde_json::Value::as_str) {
        print!("{dot}");
    } else if let Some(a) = v.as_array() {
        for i in a {
            println!("{}", serde_json::to_string(i).unwrap_or_default())
        }
    } else {
        println!("{}", serde_json::to_string_pretty(v).unwrap_or_default())
    }
}

fn print_data_human(value: &serde_json::Value) {
    if let Some(dot) = value.get("dot").and_then(serde_json::Value::as_str) {
        print!("{dot}");
    } else if let Some(items) = value.as_array() {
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
    fn terrarium_metrics_rank_long_dependency_paths() {
        let mut v = vec![
            issue("sd-1", &[], Status::Open),
            issue("sd-2", &["sd-1"], Status::Open),
            issue("sd-3", &["sd-2"], Status::Open),
        ];
        v[0].blocks.insert("sd-2".into());
        v[1].blocks.insert("sd-3".into());
        let metrics = graph_metrics(&v);
        assert_eq!(metrics["sd-1"].2, 2);
        assert!(metrics["sd-1"].3 > metrics["sd-3"].3);
    }
}
