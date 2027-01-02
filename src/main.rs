use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use rhizome::{
    capabilities,
    completions::{self, CompletionShell},
    index, jsonl,
    lock::{FileLock, LockMode},
    output::{Envelope, ExitCode, OutputArgs, OutputMode},
    ui::{self, Icon, Style},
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
    about = "Git-native issue tracker with dependency triage",
    version
)]
struct Cli {
    #[command(flatten)]
    output: OutputArgs,
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Init,
    MergeDriver {
        base: PathBuf,
        ours: PathBuf,
        theirs: PathBuf,
        path: Option<PathBuf>,
    },
    Create {
        #[arg(long)]
        title: String,
        #[arg(long = "type", default_value = "task", value_parser = ["task", "bug", "feature", "epic"])]
        issue_type: String,
        #[arg(long, default_value="2", value_parser=parse_priority)]
        priority: u8,
        #[arg(long = "labels", alias = "label", value_delimiter = ',')]
        labels: Vec<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        assignee: Option<String>,
        #[arg(long = "from")]
        from: Option<String>,
    },
    List {
        #[arg(long, value_enum)]
        status: Option<Status>,
        #[arg(long = "label")]
        label: Option<String>,
        #[arg(long)]
        unlabeled: bool,
        #[arg(long = "label-any", value_delimiter = ',')]
        label_any: Vec<String>,
        #[arg(long)]
        ready: bool,
        #[arg(long)]
        all: bool,
        #[arg(long = "type", value_parser = ["task", "bug", "feature", "epic"])]
        issue_type: Option<String>,
        #[arg(long)]
        assignee: Option<String>,
        #[arg(long, value_parser=parse_priority)]
        priority: Option<u8>,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long, default_value = "id", value_parser = ["id", "priority", "title", "created", "updated"]) ]
        sort: String,
    },
    Show {
        id: String,
    },
    Update {
        id: String,
        #[arg(long, value_enum)]
        status: Option<Status>,
        #[arg(long, value_parser=parse_priority)]
        priority: Option<u8>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        assignee: Option<String>,
        #[arg(long = "type", value_parser = ["task", "bug", "feature", "epic"])]
        issue_type: Option<String>,
        #[arg(long, value_delimiter = ',')]
        add_label: Vec<String>,
        #[arg(long, value_delimiter = ',')]
        remove_label: Vec<String>,
        #[arg(long)]
        claim: bool,
        #[arg(long = "as", requires = "claim")]
        agent: Option<String>,
        #[arg(long, requires = "claim")]
        force: bool,
    },
    Close {
        #[arg(required = true)]
        ids: Vec<String>,
        #[arg(long)]
        reason: Option<String>,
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
    Priority,
    Insights,
    Slack,
    #[command(name = "find-cycles", alias = "findCycles")]
    FindCycles,
    Ready {
        #[arg(long = "label-any", value_delimiter = ',')]
        label_any: Vec<String>,
    },
    Blocked,
    Prime,
    Sync,
    Tracks,
    Plan {
        #[command(subcommand)]
        command: PlanCommand,
    },
    Kanban {
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        assignee: Option<String>,
    },
    Diff {
        #[arg(default_value = "HEAD")]
        git_ref: String,
    },
    Block {
        id: String,
        #[arg(long = "by")]
        by: String,
    },
    Unblock {
        id: String,
        #[arg(long = "by")]
        by: Option<String>,
    },
    Search {
        query: String,
    },
    Stats,
    Doctor {
        #[arg(long)]
        fix: bool,
    },
    Completions {
        #[arg(value_enum)]
        shell: CompletionShell,
    },
    Capabilities,
}
#[derive(Subcommand)]
enum PlanCommand {
    Templates,
    Prompt {
        seed_id: String,
        #[arg(long)]
        template: Option<String>,
        #[arg(long)]
        domain: Option<String>,
    },
    Create {
        seed_id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        template: Option<String>,
    },
    Adopt {
        plan_id: String,
        #[arg(required = true)]
        seed_ids: Vec<String>,
        #[arg(long)]
        at: Option<usize>,
        #[arg(long)]
        step: Option<usize>,
        #[arg(long, conflicts_with_all=["after", "at"])]
        before: Option<String>,
        #[arg(long, conflicts_with_all=["before", "at"])]
        after: Option<String>,
    },
    Release {
        plan_id: String,
        #[arg(required = true)]
        seed_ids: Vec<String>,
    },
    Reorder {
        plan_id: String,
        #[arg(required = true)]
        seed_ids: Vec<String>,
    },
    Show {
        id: String,
    },
    List {
        #[arg(long)]
        seed: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        outcome: Option<String>,
        #[arg(long)]
        template: Option<String>,
    },
    Submit {
        seed_id: String,
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        overwrite: bool,
        #[arg(long)]
        record_decision: bool,
        #[arg(long)]
        domain: Option<String>,
    },
    Validate {
        id: String,
    },
    Outcome {
        id: String,
        #[arg(long, value_parser=["success", "partial", "failure"])]
        result: String,
        #[arg(long)]
        note: Option<String>,
    },
    Review {
        id: String,
        #[arg(long)]
        by: String,
    },
    Edit {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, num_args = 2)]
        section: Option<Vec<String>>,
        #[arg(long)]
        step: Option<usize>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, value_parser=parse_priority)]
        priority: Option<u8>,
        #[arg(long="type", value_parser=["task","bug","feature","epic"])]
        issue_type: Option<String>,
    },
}
#[derive(Subcommand)]
enum DepCommand {
    List {
        id: String,
    },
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
    List {
        id: String,
    },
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
    #[value(alias = "in_progress")]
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
    #[serde(rename = "plan_id", default, skip_serializing_if = "Option::is_none")]
    plan_id: Option<String>,
    #[serde(
        rename = "plan_step_index",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    plan_step_index: Option<usize>,
    #[serde(rename = "requires_plan", default, skip_serializing_if = "is_false")]
    requires_plan: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    close_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    discovered_from: Option<String>,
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
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    id: String,
    seed: String,
    template: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    status: String,
    revision: u64,
    sections: serde_json::Value,
    children: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    adopted_children: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outcome_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_by: Option<String>,
    created_at: String,
    updated_at: String,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}
fn parse_priority(value: &str) -> std::result::Result<u8, String> {
    let value = value
        .strip_prefix('P')
        .or_else(|| value.strip_prefix('p'))
        .unwrap_or(value);
    value
        .parse::<u8>()
        .ok()
        .filter(|n| *n <= 4)
        .ok_or_else(|| "priority must be P0 through P4".into())
}
fn default_type() -> String {
    "task".into()
}
fn is_false(value: &bool) -> bool {
    !*value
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

fn cli_command() -> clap::Command {
    Cli::command()
        .mut_arg("robot", |arg| arg.global(true))
        .mut_arg("format", |arg| arg.global(true))
        .mut_arg("quiet", |arg| arg.global(true))
}
#[tokio::main]
async fn main() -> Result<std::process::ExitCode> {
    let matches = match cli_command().try_get_matches() {
        Ok(m) => m,
        Err(err) => {
            if matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                err.print()?;
                return Ok(std::process::ExitCode::SUCCESS);
            }
            let args: Vec<String> = std::env::args().skip(1).collect();
            let mode = if args.iter().any(|a| a == "--json") {
                OutputMode::Json
            } else {
                OutputMode::for_stdout(args.iter().map(String::as_str)).unwrap_or(OutputMode::Table)
            };
            let quiet = args.iter().any(|a| a == "--quiet" || a == "-q");
            if mode != OutputMode::Table {
                rhizome::output::emit_failure(
                    mode,
                    rhizome::output::ErrorCode::Usage,
                    &err.to_string(),
                    quiet,
                )?;
                return Ok(std::process::ExitCode::from(ExitCode::Usage as u8));
            }
            err.exit();
        }
    };
    let cli = Cli::from_arg_matches(&matches)?;
    let output_mode = if cli.json {
        OutputMode::Json
    } else {
        cli.output.resolve()
    };
    let dot = matches!(&cli.command, Command::Graph { dot: true, .. });
    let quiet = cli.output.quiet;
    let view = match &cli.command {
        Command::Triage { .. } => "Triage",
        Command::Graph { .. } => "Graph",
        Command::Show { .. } => "Issue",
        Command::Doctor { .. } => "Doctor",
        Command::Dep { .. } => "Dependencies",
        Command::Label { .. } => "Labels",
        Command::Stats => "Stats",
        Command::Prime => "Prime",
        Command::Sync => "Sync",
        Command::Tracks => "Tracks",
        Command::Plan { .. } => "Plan",
        Command::Kanban { .. } => "Kanban",
        Command::Diff { .. } => "Diff",
        _ => "Issues",
    };
    if let Command::Completions { shell } = &cli.command {
        let mut command = cli_command();
        let mut output = Vec::new();
        completions::generate_completions(&mut command, *shell, &mut output);
        std::io::Write::write_all(&mut std::io::stdout().lock(), &output)?;
        return Ok(std::process::ExitCode::SUCCESS);
    }
    if let Command::Capabilities = &cli.command {
        if !quiet {
            let command = cli_command();
            let caps = capabilities::from_clap("seeds", &command);
            println!("{}", capabilities::format_capabilities(&caps, output_mode)?);
        }
        return Ok(std::process::ExitCode::SUCCESS);
    }
    if let Command::MergeDriver {
        base,
        ours,
        theirs,
        path: _,
    } = &cli.command
    {
        match run_merge_driver(base, ours, theirs) {
            Ok(()) => return Ok(std::process::ExitCode::SUCCESS),
            Err(e) => {
                let code = if e.is::<MergeConflict>() {
                    ExitCode::Conflict
                } else {
                    ExitCode::General
                };
                eprintln!(
                    "{}",
                    ui::diagnostic(
                        ui::DiagnosticLevel::Error,
                        &format!("{e:#}"),
                        Style::for_stdout()
                    )
                );
                return Ok(std::process::ExitCode::from(code as u8));
            }
        }
    }
    match run(cli.command).await {
        Ok(data) => {
            if dot {
                if !quiet {
                    if let Some(dot) = data.get("dot").and_then(serde_json::Value::as_str) {
                        print!("{dot}");
                    }
                }
            } else if !quiet {
                match output_mode {
                    OutputMode::Table => print_data_human(view, &data),
                    mode => println!("{}", Envelope::success(data).serialize(mode)?),
                }
            }
            Ok(std::process::ExitCode::SUCCESS)
        }
        Err(e) => {
            let (code, err_code) = if e.is::<ClaimConflict>() {
                (ExitCode::Conflict, rhizome::output::ErrorCode::Conflict)
            } else if e.is::<IssueNotFound>() {
                (ExitCode::NotFound, rhizome::output::ErrorCode::NotFound)
            } else {
                (ExitCode::General, rhizome::output::ErrorCode::General)
            };
            if output_mode != OutputMode::Table {
                rhizome::output::emit_failure(output_mode, err_code, &format!("{e:#}"), quiet)?;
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
            Ok(std::process::ExitCode::from(code as u8))
        }
    }
}

#[derive(Debug)]
struct MergeConflict(String);

impl std::fmt::Display for MergeConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MergeConflict {}

fn run_merge_driver(base: &Path, ours: &Path, theirs: &Path) -> Result<()> {
    let base_s = fs::read_to_string(base)
        .with_context(|| format!("failed to read base file {}", base.display()))?;
    let ours_s = fs::read_to_string(ours)
        .with_context(|| format!("failed to read ours file {}", ours.display()))?;
    let theirs_s = fs::read_to_string(theirs)
        .with_context(|| format!("failed to read theirs file {}", theirs.display()))?;
    match rhizome::merge::merge_jsonl_3way(&base_s, &ours_s, &theirs_s) {
        Ok(merged) => {
            jsonl::atomic_write(ours, merged.as_bytes())
                .with_context(|| format!("failed to write merged output to {}", ours.display()))?;
            Ok(())
        }
        Err(rhizome::merge::MergeError::Conflicts(conflicts)) => Err(anyhow::Error::new(
            MergeConflict(format!("merge conflict on {} row(s)", conflicts.len())),
        )),
        Err(e) => Err(anyhow::Error::new(e)),
    }
}

fn is_inside_git_work_tree(root: &Path) -> bool {
    std::process::Command::new("git")
        .args([
            "-C",
            &root.to_string_lossy(),
            "rev-parse",
            "--is-inside-work-tree",
        ])
        .output()
        .is_ok_and(|out| {
            out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "true"
        })
}

fn update_gitattributes(root: &Path) -> Result<()> {
    let gitattributes_path = root.join(".gitattributes");
    let existing = fs::read_to_string(&gitattributes_path).unwrap_or_default();

    let mut targets = vec![".seeds/issues.jsonl", ".seeds/plans.jsonl"];
    for optional in [".seeds/templates.jsonl"] {
        if root.join(optional).exists() {
            targets.push(optional);
        }
    }

    let mut seen_targets = HashSet::new();
    let mut lines: Vec<String> = Vec::new();
    for line in existing.lines() {
        let mut tokens = line.split_whitespace();
        if let Some(first) = tokens.next() {
            let rest: Vec<&str> = tokens.collect();
            let is_seeds_jsonl = first.starts_with(".seeds/") && first.ends_with(".jsonl");
            if is_seeds_jsonl && rest.iter().any(|t| t.starts_with("merge=")) {
                seen_targets.insert(first.to_owned());
                if rest.contains(&"merge=union") {
                    let updated_rest: Vec<&str> = rest
                        .into_iter()
                        .map(|t| {
                            if t == "merge=union" {
                                "merge=seeds-jsonl"
                            } else {
                                t
                            }
                        })
                        .collect();
                    lines.push(format!("{first} {}", updated_rest.join(" ")));
                    continue;
                }
            }
        }
        lines.push(line.to_owned());
    }

    for target in targets {
        if !seen_targets.contains(target) {
            lines.push(format!("{target} merge=seeds-jsonl"));
        }
    }

    let mut content = lines.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    jsonl::atomic_write(&gitattributes_path, content.as_bytes())?;
    Ok(())
}

fn register_git_merge_driver(root: &Path) -> Result<()> {
    if !is_inside_git_work_tree(root) {
        return Ok(());
    }
    let root_str = root.to_string_lossy();
    let name_out = std::process::Command::new("git")
        .args([
            "-C",
            &root_str,
            "config",
            "merge.seeds-jsonl.name",
            "seeds JSONL 3-way merge by row id",
        ])
        .output()?;
    if !name_out.status.success() {
        bail!(
            "git config merge.seeds-jsonl.name failed: {}",
            String::from_utf8_lossy(&name_out.stderr).trim()
        );
    }
    let driver_out = std::process::Command::new("git")
        .args([
            "-C",
            &root_str,
            "config",
            "merge.seeds-jsonl.driver",
            "seeds merge-driver %O %A %B %P",
        ])
        .output()?;
    if !driver_out.status.success() {
        bail!(
            "git config merge.seeds-jsonl.driver failed: {}",
            String::from_utf8_lossy(&driver_out.stderr).trim()
        );
    }
    Ok(())
}

fn check_merge_strategy(root: &Path) -> serde_json::Value {
    let in_git = is_inside_git_work_tree(root);
    let root_str = root.to_string_lossy();

    let attribute = if in_git {
        std::process::Command::new("git")
            .args([
                "-C",
                &root_str,
                "check-attr",
                "merge",
                "--",
                ".seeds/issues.jsonl",
            ])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| {
                let s = String::from_utf8_lossy(&out.stdout);
                s.trim()
                    .rsplit_once("merge: ")
                    .map(|(_, val)| val.trim().to_owned())
            })
            .map(|val| {
                if val == "unspecified" || val == "unset" {
                    "missing".to_owned()
                } else {
                    val
                }
            })
            .unwrap_or_else(|| "missing".to_owned())
    } else {
        fs::read_to_string(root.join(".gitattributes"))
            .ok()
            .and_then(|content| {
                content.lines().find_map(|line| {
                    let mut tokens = line.split_whitespace();
                    if tokens.next()? == ".seeds/issues.jsonl" {
                        tokens
                            .find_map(|t| t.strip_prefix("merge="))
                            .map(str::to_owned)
                    } else {
                        None
                    }
                })
            })
            .unwrap_or_else(|| "missing".to_owned())
    };

    let driver = if in_git {
        std::process::Command::new("git")
            .args([
                "-C",
                &root_str,
                "config",
                "--get",
                "merge.seeds-jsonl.driver",
            ])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    let status = if attribute == "missing" {
        "missing"
    } else if attribute == "union" {
        "merge=union"
    } else if in_git && driver.is_none() {
        "unregistered"
    } else if attribute == "seeds-jsonl" {
        "ok"
    } else {
        attribute.as_str()
    };

    serde_json::json!({
        "status": status,
        "attribute": attribute,
        "driver": driver,
    })
}

async fn run(cmd: Command) -> Result<serde_json::Value> {
    let root = store_root()?;
    match cmd {
        Command::Init => {
            let seeds_dir = root.join(".seeds");
            fs::create_dir_all(&seeds_dir)?;
            let _lock = FileLock::acquire(
                seeds_dir.join("lock"),
                LockMode::Exclusive,
                Duration::from_secs(5),
            )?;
            let ignore = seeds_dir.join(".gitignore");
            let mut existing = fs::read_to_string(&ignore).unwrap_or_default();
            for pattern in ["lock", "*.lock", "index.db*", "plan-transaction.json"] {
                if !existing.lines().any(|line| line.trim() == pattern) {
                    if !existing.is_empty() && !existing.ends_with('\n') {
                        existing.push('\n');
                    }
                    existing.push_str(pattern);
                    existing.push('\n');
                }
            }
            jsonl::atomic_write(&ignore, existing.as_bytes())?;
            let config_path = seeds_dir.join("config.yaml");
            if !config_path.exists() {
                let raw_project = root.file_name().and_then(|v| v.to_str()).unwrap_or("seeds");
                let project: String = raw_project
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                    .collect();
                let project = if project.is_empty() {
                    "seeds".to_owned()
                } else {
                    project
                };
                jsonl::atomic_write(
                    &config_path,
                    serde_yaml::to_string(&Config { project })?.as_bytes(),
                )?;
            }
            let data_path = root.join(DATA);
            if !data_path.exists() {
                jsonl::atomic_write(&data_path, b"")?;
            }
            update_gitattributes(&root)?;
            register_git_merge_driver(&root)?;
            refresh(&root).await?;
            Ok(serde_json::json!({"initialized":true,"path":DATA}))
        }
        Command::Create {
            title,
            issue_type,
            priority,
            labels,
            description,
            assignee,
            from,
        } => {
            mutate(&root, |issues| {
                let id = next_id(&root, issues)?;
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
                    plan_id: None,
                    plan_step_index: None,
                    requires_plan: false,
                    close_reason: None,
                    discovered_from: from,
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
            unlabeled,
            label_any,
            ready,
            all,
            issue_type,
            assignee,
            priority,
            limit,
            sort,
        } => {
            let issues = load_indexed(&root).await?;
            let mut out: Vec<_> = issues
                .iter()
                .filter(|i| status.map_or(all || i.status != Status::Closed, |s| i.status == s))
                .filter(|i| issue_type.as_ref().is_none_or(|t| &i.issue_type == t))
                .filter(|i| {
                    assignee
                        .as_ref()
                        .is_none_or(|a| i.assignee.as_ref() == Some(a))
                })
                .filter(|i| priority.is_none_or(|p| i.priority == p))
                .filter(|i| label.as_ref().is_none_or(|l| i.labels.contains(l)))
                .filter(|i| !unlabeled || i.labels.is_empty())
                .filter(|i| label_any.is_empty() || label_any.iter().any(|l| i.labels.contains(l)))
                .filter(|i| !ready || is_ready(i, &issues))
                .cloned()
                .collect();
            out.sort_by(|a, b| {
                match sort.as_str() {
                    "priority" => a.priority.cmp(&b.priority),
                    "title" => a.title.cmp(&b.title),
                    "created" => a.created_at.cmp(&b.created_at),
                    "updated" => a.updated_at.cmp(&b.updated_at),
                    _ => a.id.cmp(&b.id),
                }
                .then(a.id.cmp(&b.id))
            });
            if let Some(limit) = limit {
                out.truncate(limit);
            }
            Ok(serde_json::to_value(out)?)
        }
        Command::Show { id } => {
            let issues = load_indexed(&root).await?;
            Ok(serde_json::to_value(ensure(&issues, &id)?)?)
        }
        Command::Update {
            id,
            status,
            priority,
            title,
            description,
            assignee,
            issue_type,
            add_label,
            remove_label,
            claim,
            agent,
            force,
        } => {
            let agent =
                agent.unwrap_or_else(|| std::env::var("USER").unwrap_or_else(|_| "agent".into()));
            mutate(&root, |v| {
                let i = ensure_mut(v, &id)?;
                if claim
                    && !force
                    && (i.status == Status::Closed
                        || i.assignee.as_ref().is_some_and(|a| a != &agent))
                {
                    return Err(ClaimConflict(format!(
                        "issue {id} is closed or claimed by another assignee"
                    ))
                    .into());
                }
                if let Some(s) = status {
                    i.status = s
                }
                if let Some(p) = priority {
                    i.priority = p
                }
                if let Some(title) = title {
                    i.title = title;
                }
                if let Some(description) = description {
                    i.description = Some(description);
                }
                if let Some(assignee) = assignee {
                    i.assignee = Some(assignee);
                }
                if let Some(issue_type) = issue_type {
                    i.issue_type = issue_type;
                }
                i.labels.extend(add_label);
                for label in remove_label {
                    i.labels.remove(&label);
                }
                if claim {
                    i.status = Status::InProgress;
                    i.assignee = Some(agent);
                    i.closed_at = None;
                    i.close_reason = None;
                }
                i.updated_at = chrono_like_now();
                Ok(serde_json::to_value(i.clone())?)
            })
            .await
        }
        Command::Close { ids, reason } => {
            mutate(&root, |v| {
                for id in &ids {
                    ensure(v, id)?;
                }
                let mut closed = Vec::new();
                for id in ids {
                    let i = ensure_mut(v, &id)?;
                    i.status = Status::Closed;
                    i.closed_at = Some(chrono_like_now());
                    i.updated_at = chrono_like_now();
                    if reason.is_some() {
                        i.close_reason = reason.clone();
                    }
                    closed.push(i.clone());
                }
                if closed.len() == 1 {
                    Ok(serde_json::to_value(&closed[0])?)
                } else {
                    Ok(serde_json::to_value(closed)?)
                }
            })
            .await
        }
        Command::Dep {
            command: DepCommand::List { id },
        } => {
            let v = load_indexed(&root).await?;
            Ok(serde_json::to_value(&ensure(&v, &id)?.dependencies)?)
        }
        Command::Dep { command } => {
            mutate(&root, |v| {
                match command {
                    DepCommand::List { .. } => unreachable!(),
                    DepCommand::Add { id, blocked_by_id } => {
                        add_dependency(v, &id, &blocked_by_id)?;
                    }
                    DepCommand::Rm { id, blocked_by_id } => {
                        remove_dependency(v, &id, &blocked_by_id)?;
                    }
                }
                Ok(serde_json::json!({"issues":v}))
            })
            .await
        }
        Command::Block { id, by } => {
            mutate(&root, |v| {
                add_dependency(v, &id, &by)?;
                Ok(serde_json::json!({ "id": id, "blockedBy": by }))
            })
            .await
        }
        Command::Unblock { id, by } => {
            mutate(&root, |v| {
                let blocker = match by {
                    Some(b) => b,
                    None => {
                        let issue = v
                            .iter()
                            .find(|i| i.id == id)
                            .ok_or_else(|| anyhow::anyhow!("issue not found: {id}"))?;
                        match issue.dependencies.len() {
                            0 => bail!("issue {id} has no blockers"),
                            1 => issue.dependencies.iter().next().unwrap().clone(),
                            n => bail!("issue {id} has {n} blockers; specify --by <blocker_id>"),
                        }
                    }
                };
                remove_dependency(v, &id, &blocker)?;
                Ok(serde_json::json!({ "id": id, "unblockedBy": blocker }))
            })
            .await
        }
        Command::Label {
            command: LabelCommand::List { id },
        } => {
            let v = load_indexed(&root).await?;
            Ok(serde_json::to_value(&ensure(&v, &id)?.labels)?)
        }
        Command::Label { command } => {
            mutate(&root, |v| {
                match command {
                    LabelCommand::List { .. } => unreachable!(),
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
            let v = load_indexed(&root).await?;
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
            let v = load_indexed(&root).await?;
            let v: Vec<_> = v
                .into_iter()
                .filter(|i| !open_only || i.status != Status::Closed)
                .collect();
            if dot {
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
        Command::Priority | Command::Insights | Command::Slack | Command::FindCycles => {
            let issues = load_indexed(&root).await?;
            let metrics = graph_metrics(&issues);
            let cycles = find_cycles(&issues);
            match cmd {
                Command::FindCycles => Ok(serde_json::to_value(cycles)?),
                Command::Insights => Ok(
                    serde_json::json!({"issues": issues.len(), "edges": issues.iter().map(|i| i.dependencies.len()).sum::<usize>(), "cycles": cycles, "ready": issues.iter().filter(|i| is_ready(i, &issues)).count()}),
                ),
                Command::Priority => {
                    let mut ranked: Vec<_> = issues.iter().filter(|i| i.status != Status::Closed).map(|i| serde_json::json!({"id": i.id, "title": i.title, "priority": i.priority, "score": metrics[&i.id].3})).collect();
                    ranked.sort_by(|a, b| {
                        b["score"]
                            .as_f64()
                            .unwrap_or_default()
                            .total_cmp(&a["score"].as_f64().unwrap_or_default())
                            .then(a["id"].as_str().cmp(&b["id"].as_str()))
                    });
                    Ok(serde_json::to_value(ranked)?)
                }
                Command::Slack => {
                    if !cycles.is_empty() {
                        bail!("slack is undefined for cyclic dependency graphs");
                    }
                    let max = metrics.values().map(|v| v.2).max().unwrap_or(0);
                    let mut depths: HashMap<&str, usize> = HashMap::new();
                    fn depth<'a>(
                        id: &'a str,
                        issues: &'a [Issue],
                        memo: &mut HashMap<&'a str, usize>,
                    ) -> usize {
                        if let Some(value) = memo.get(id) {
                            return *value;
                        }
                        let result = issues
                            .iter()
                            .find(|i| i.id == id)
                            .map(|i| {
                                i.dependencies
                                    .iter()
                                    .filter(|d| issues.iter().any(|x| &x.id == *d))
                                    .map(|d| 1 + depth(d, issues, memo))
                                    .max()
                                    .unwrap_or(0)
                            })
                            .unwrap_or(0);
                        memo.insert(id, result);
                        result
                    }
                    Ok(serde_json::to_value(issues.iter().map(|i| serde_json::json!({"id": i.id, "slack": max.saturating_sub(depth(&i.id, &issues, &mut depths) + metrics[&i.id].2)})).collect::<Vec<_>>())?)
                }
                _ => unreachable!(),
            }
        }
        Command::Ready { .. } | Command::Blocked | Command::Search { .. } | Command::Stats => {
            let issues = load_indexed(&root).await?;
            match cmd {
                Command::Ready { label_any } => Ok(serde_json::to_value(
                    issues
                        .iter()
                        .filter(|i| is_ready(i, &issues))
                        .filter(|i| {
                            label_any.is_empty() || label_any.iter().any(|l| i.labels.contains(l))
                        })
                        .collect::<Vec<_>>(),
                )?),
                Command::Blocked => Ok(serde_json::to_value(
                    issues
                        .iter()
                        .filter(|i| {
                            i.status != Status::Closed
                                && !i.dependencies.iter().all(|d| {
                                    issues
                                        .iter()
                                        .find(|x| &x.id == d)
                                        .is_none_or(|x| x.status == Status::Closed)
                                })
                        })
                        .collect::<Vec<_>>(),
                )?),
                Command::Search { query } => {
                    let q = query.to_lowercase();
                    Ok(serde_json::to_value(
                        issues
                            .iter()
                            .filter(|i| {
                                i.title.to_lowercase().contains(&q)
                                    || i.description
                                        .as_ref()
                                        .is_some_and(|d| d.to_lowercase().contains(&q))
                            })
                            .collect::<Vec<_>>(),
                    )?)
                }
                Command::Stats => Ok(
                    serde_json::json!({"total":issues.len(), "open":issues.iter().filter(|i| i.status == Status::Open).count(), "inProgress":issues.iter().filter(|i| i.status == Status::InProgress).count(), "closed":issues.iter().filter(|i| i.status == Status::Closed).count(), "ready":issues.iter().filter(|i| is_ready(i, &issues)).count()}),
                ),
                _ => unreachable!(),
            }
        }
        Command::Doctor { fix } => {
            let seeds_dir = root.join(".seeds");
            let lock_path = seeds_dir.join("lock");
            let db_path = seeds_dir.join("index.db");
            if fix {
                fs::create_dir_all(&seeds_dir)?;
                let _lock =
                    FileLock::acquire(&lock_path, LockMode::Exclusive, Duration::from_secs(5))?;
                refresh(&root).await?;
            }
            let source = index::Source {
                path: seeds_dir.join("index.db.source.jsonl"),
            };
            let report =
                rhizome::doctor::doctor(&seeds_dir, &lock_path, &db_path, &[source], 1).await?;
            let merge_strategy = check_merge_strategy(&root);
            Ok(serde_json::json!({
                "storeRootExists": report.store_root_exists,
                "lockWritable": report.lock_writable,
                "indexFresh": report.index_fresh,
                "schemaVersion": report.schema_version,
                "mergeStrategy": merge_strategy,
            }))
        }
        Command::Prime => {
            let issues = load_indexed(&root).await?;
            let open_count = issues.iter().filter(|i| i.status != Status::Closed).count();
            let ready_count = issues.iter().filter(|i| is_ready(i, &issues)).count();
            let blocked_count = issues
                .iter()
                .filter(|i| i.status != Status::Closed && !is_ready(i, &issues))
                .count();
            let primer = "Seeds workflow: 1) `sd ready` to find unblocked work; 2) `sd update <id> --claim` to claim an issue; 3) `sd close <id>` when done; 4) `sd sync` to validate, stage, and commit `.seeds/`.";
            Ok(serde_json::json!({
                "primer": primer,
                "summary": {
                    "open": open_count,
                    "ready": ready_count,
                    "blocked": blocked_count,
                    "total": issues.len(),
                }
            }))
        }
        Command::Sync => {
            let _lock = FileLock::acquire(
                root.join(".seeds/lock"),
                LockMode::Exclusive,
                Duration::from_secs(5),
            )?;
            recover_plan_transaction(&root)?;
            let _issues = load(&root)?;
            let staged_other = std::process::Command::new("git")
                .args(["diff", "--cached", "--name-only", "--", ":!.seeds"])
                .current_dir(&root)
                .output()?;
            if !staged_other.status.success() {
                bail!(
                    "git diff --cached failed: {}",
                    String::from_utf8_lossy(&staged_other.stderr).trim()
                );
            }
            if !String::from_utf8_lossy(&staged_other.stdout)
                .trim()
                .is_empty()
            {
                bail!("refusing to commit: unrelated staged files exist outside .seeds");
            }
            let add_out = std::process::Command::new("git")
                .args(["add", ".seeds"])
                .current_dir(&root)
                .output()?;
            if !add_out.status.success() {
                bail!(
                    "git add .seeds failed: {}",
                    String::from_utf8_lossy(&add_out.stderr).trim()
                );
            }
            let diff_status = std::process::Command::new("git")
                .args(["diff", "--cached", "--quiet", "--", ".seeds"])
                .current_dir(&root)
                .status()?;
            if diff_status.success() {
                return Ok(serde_json::json!({
                    "synced": true,
                    "committed": false,
                    "message": "nothing to commit"
                }));
            }
            let commit_out = std::process::Command::new("git")
                .args(["commit", "-m", "chore(seeds): sync issues", "--", ".seeds"])
                .current_dir(&root)
                .output()?;
            if !commit_out.status.success() {
                bail!(
                    "git commit failed: {}",
                    String::from_utf8_lossy(&commit_out.stderr).trim()
                );
            }
            Ok(serde_json::json!({
                "synced": true,
                "committed": true,
                "message": "committed .seeds changes"
            }))
        }
        Command::Tracks => {
            let issues = load_indexed(&root).await?;
            let tracks = compute_tracks(&issues);
            Ok(serde_json::json!({
                "tracks": tracks,
                "totalTracks": tracks.len(),
            }))
        }
        Command::Plan { command } => run_plan(&root, command).await,
        Command::Kanban { label, assignee } => {
            let issues = load_indexed(&root).await?;
            let filtered: Vec<&Issue> = issues
                .iter()
                .filter(|i| label.as_ref().is_none_or(|l| i.labels.contains(l)))
                .filter(|i| {
                    assignee
                        .as_ref()
                        .is_none_or(|a| i.assignee.as_ref() == Some(a))
                })
                .collect();
            let mut open = Vec::new();
            let mut in_progress = Vec::new();
            let mut blocked = Vec::new();
            let mut closed = Vec::new();
            for issue in filtered {
                match issue.status {
                    Status::Closed => closed.push(issue),
                    Status::InProgress => in_progress.push(issue),
                    Status::Open => {
                        if is_ready(issue, &issues) {
                            open.push(issue);
                        } else {
                            blocked.push(issue);
                        }
                    }
                }
            }
            Ok(serde_json::json!({
                "open": open,
                "in_progress": in_progress,
                "blocked": blocked,
                "closed": closed,
            }))
        }
        Command::Diff { git_ref } => {
            let verify = std::process::Command::new("git")
                .args(["rev-parse", "--verify", &git_ref])
                .current_dir(&root)
                .output()?;
            if !verify.status.success() {
                bail!("invalid git ref: {git_ref}");
            }
            let toplevel_out = std::process::Command::new("git")
                .args(["rev-parse", "--show-toplevel"])
                .current_dir(&root)
                .output()?;
            if !toplevel_out.status.success() {
                bail!(
                    "git rev-parse --show-toplevel failed: {}",
                    String::from_utf8_lossy(&toplevel_out.stderr).trim()
                );
            }
            let toplevel = fs::canonicalize(String::from_utf8_lossy(&toplevel_out.stdout).trim())?;
            let data_abs = fs::canonicalize(&root)?.join(DATA);
            let rel_data = data_abs
                .strip_prefix(&toplevel)
                .unwrap_or_else(|_| std::path::Path::new(DATA));
            let rel_spec = rel_data.to_string_lossy().replace('\\', "/");
            let show_spec = format!("{git_ref}:{rel_spec}");
            let show_out = std::process::Command::new("git")
                .args(["show", &show_spec])
                .current_dir(&root)
                .output()?;
            let baseline_issues: Vec<Issue> = if show_out.status.success() {
                let text = String::from_utf8_lossy(&show_out.stdout);
                text.lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(serde_json::from_str)
                    .collect::<std::result::Result<Vec<Issue>, _>>()?
            } else {
                let stderr = String::from_utf8_lossy(&show_out.stderr);
                if stderr.contains("does not exist in")
                    || stderr.contains("exists on disk, but not in")
                {
                    Vec::new()
                } else {
                    bail!("git show {show_spec} failed: {}", stderr.trim());
                }
            };
            let current_issues = load(&root)?;
            let diff = compute_diff(&baseline_issues, &current_issues)?;
            Ok(serde_json::json!({
                "ref": git_ref,
                "added": diff.added,
                "removed": diff.removed,
                "changed": diff.changed,
            }))
        }
        Command::Completions { .. } | Command::Capabilities | Command::MergeDriver { .. } => {
            unreachable!("handled before run")
        }
    }
}

fn read_plans(root: &Path) -> Result<Vec<Plan>> {
    let path = root.join(".seeds/plans.jsonl");
    if !path.exists() {
        return Ok(vec![]);
    }
    let mut reader = jsonl::open_jsonl(&path)?;
    let mut rows = Vec::new();
    while let Some(p) = reader.read_next::<Plan>()? {
        rows.push(p)
    }
    Ok(rows)
}
fn write_plans(root: &Path, plans: &[Plan]) -> Result<()> {
    jsonl::atomic_write_jsonl(root.join(".seeds/plans.jsonl"), plans)?;
    Ok(())
}
#[derive(Serialize, Deserialize)]
struct PlanJournal {
    issues: Vec<Issue>,
    plans: Vec<Plan>,
}
fn recover_plan_transaction(root: &Path) -> Result<()> {
    let path = root.join(".seeds/plan-transaction.json");
    if !path.exists() {
        return Ok(());
    }
    let journal: PlanJournal = serde_json::from_slice(&fs::read(&path)?)?;
    jsonl::atomic_write_jsonl(root.join(DATA), &journal.issues)?;
    write_plans(root, &journal.plans)?;
    fs::remove_file(path)?;
    Ok(())
}
async fn persist_plan_transaction(root: &Path, issues: &[Issue], plans: &[Plan]) -> Result<()> {
    update_gitattributes(root)?;
    let path = root.join(".seeds/plan-transaction.json");
    let journal = PlanJournal {
        issues: issues.to_vec(),
        plans: plans.to_vec(),
    };
    jsonl::atomic_write(&path, &serde_json::to_vec(&journal)?)?;
    jsonl::atomic_write_jsonl(root.join(DATA), issues)?;
    write_plans(root, plans)?;
    fs::remove_file(path)?;
    refresh(root).await?;
    Ok(())
}
fn resolve_plan(plans: &[Plan], id: &str) -> Result<usize> {
    plans
        .iter()
        .position(|p| p.id == id || p.seed == id)
        .ok_or_else(|| anyhow::anyhow!("plan not found: {id}"))
}
fn plan_id(plans: &[Plan]) -> String {
    let mut n = 0u32;
    loop {
        let id = format!("pl-{:06x}", getrandom::u32().unwrap_or(n));
        if !plans.iter().any(|p| p.id == id) {
            return id;
        }
        n += 1
    }
}

fn valid_mulch_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn mulch_repo_root(root: &Path) -> Option<PathBuf> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    let store = fs::canonicalize(root).ok()?;
    if output.status.success() {
        let repo = fs::canonicalize(String::from_utf8_lossy(&output.stdout).trim()).ok()?;
        return store.starts_with(&repo).then_some(repo);
    }
    Some(store)
}

fn safe_mulch_path(root: &Path, relative: &Path) -> Option<PathBuf> {
    let repo = mulch_repo_root(root)?;
    let mulch = fs::canonicalize(repo.join(".mulch")).ok()?;
    if !mulch.starts_with(&repo) || !mulch.is_dir() {
        return None;
    }
    let candidate = fs::canonicalize(mulch.join(relative)).ok()?;
    candidate.starts_with(&mulch).then_some(candidate)
}

fn infer_plan_domain(root: &Path, seed: &Issue, explicit: Option<&str>) -> Option<String> {
    if let Some(domain) = explicit.filter(|value| !value.is_empty()) {
        return valid_mulch_domain(domain).then(|| domain.to_owned());
    }
    let config_path = safe_mulch_path(root, Path::new("mulch.config.yaml"))?;
    let config = fs::read_to_string(config_path).ok()?;
    let value: serde_yaml::Value = serde_yaml::from_str(&config).ok()?;
    let domains = value.get("domains")?.as_mapping()?;
    let names: Vec<String> = domains
        .keys()
        .filter_map(|key| {
            key.as_str()
                .filter(|name| valid_mulch_domain(name))
                .map(str::to_owned)
        })
        .collect();
    for label in &seed.labels {
        if names.iter().any(|name| name == label) {
            return Some(label.clone());
        }
    }
    let refs = extract_plan_path_refs(seed.description.as_deref().unwrap_or(""));
    if refs.is_empty() {
        return None;
    }
    let changed = std::process::Command::new("git")
        .args(["diff", "--name-only", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::to_owned)
                .collect::<HashSet<_>>()
        });
    let matched: Vec<&str> = changed
        .as_ref()
        .filter(|set| !set.is_empty())
        .map(|set| {
            refs.iter()
                .filter(|path| set.contains(*path))
                .map(String::as_str)
                .collect()
        })
        .filter(|paths: &Vec<&str>| !paths.is_empty())
        .unwrap_or_else(|| refs.iter().map(String::as_str).collect());
    for path in matched {
        for segment in path.split('/') {
            if names.iter().any(|name| name == segment) {
                return Some(segment.to_owned());
            }
        }
    }
    None
}

fn extract_plan_path_refs(text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for token in text.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.' && c != '/'
        });
        if cleaned.contains('/')
            && cleaned
                .rsplit('/')
                .next()
                .is_some_and(|part| part.contains('.'))
        {
            if !paths.iter().any(|path| path == cleaned) {
                paths.push(cleaned.to_owned());
            }
        }
    }
    paths
}

fn plan_prior_art(
    root: &Path,
    domain: &str,
    section: &str,
    hint: Option<&str>,
) -> Vec<serde_json::Value> {
    if !valid_mulch_domain(domain) {
        return Vec::new();
    }
    let types: Vec<&str> = match hint {
        Some(value) => vec![value],
        None => match section {
            "approach" => vec!["pattern", "decision"],
            "risks" => vec!["failure"],
            "acceptance" => vec!["guide"],
            _ => Vec::new(),
        },
    };
    let Some(expertise_dir) = safe_mulch_path(root, Path::new("expertise")) else {
        return Vec::new();
    };
    let Some(path) = safe_mulch_path(
        root,
        Path::new("expertise")
            .join(format!("{domain}.jsonl"))
            .as_path(),
    ) else {
        return Vec::new();
    };
    if !path.starts_with(expertise_dir) || !path.is_file() {
        return Vec::new();
    }
    let Ok(contents) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut results = Vec::new();
    for wanted in types {
        for line in contents.lines() {
            let Ok(record) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if record["type"].as_str() != Some(wanted) {
                continue;
            }
            let Some(id) = record["id"].as_str() else {
                continue;
            };
            let title = record["name"].as_str();
            let body = record["description"]
                .as_str()
                .or_else(|| record["content"].as_str())
                .or_else(|| record["rationale"].as_str())
                .unwrap_or("");
            let summary = match (title, body.is_empty()) {
                (Some(title), false) => format!("{title}: {body}"),
                (Some(title), true) => title.to_owned(),
                (None, false) => body.to_owned(),
                (None, true) => continue,
            };
            let summary: String = summary.chars().take(240).collect();
            results.push(serde_json::json!({"id":id,"type":wanted,"summary":summary,"relevance":1.0 - results.len() as f64 * 0.1}));
            if results.len() == 5 {
                return results;
            }
        }
    }
    results
}

async fn run_plan(root: &Path, command: PlanCommand) -> Result<serde_json::Value> {
    if root.join(".seeds/plan-transaction.json").exists()
        && matches!(
            &command,
            PlanCommand::Show { .. }
                | PlanCommand::List { .. }
                | PlanCommand::Templates
                | PlanCommand::Prompt { .. }
                | PlanCommand::Validate { .. }
        )
    {
        bail!("a plan transaction needs recovery; run a Seeds mutation first")
    }
    match command {
        PlanCommand::Show { id } => {
            let plans = read_plans(root)?;
            let plan = &plans[resolve_plan(&plans, &id)?];
            let issues = load(root)?;
            let config = fs::read(root.join(".seeds/config.yaml"))
                .ok()
                .and_then(|b| serde_yaml::from_slice::<serde_yaml::Value>(&b).ok());
            let max_depth = config
                .as_ref()
                .and_then(|v| v.get("max_plan_depth"))
                .and_then(serde_yaml::Value::as_u64)
                .unwrap_or(3) as usize;
            return Ok(build_plan_tree(
                plan,
                &plans,
                &issues,
                1,
                max_depth,
                &mut HashSet::new(),
            ));
        }
        PlanCommand::List {
            seed,
            status,
            outcome,
            template,
        } => {
            if status
                .as_ref()
                .is_some_and(|s| !["draft", "approved", "active", "done"].contains(&s.as_str()))
            {
                bail!("invalid plan status filter")
            }
            if outcome
                .as_ref()
                .is_some_and(|s| !["success", "partial", "failure"].contains(&s.as_str()))
            {
                bail!("invalid plan outcome filter")
            }
            let plans = read_plans(root)?;
            return serde_json::to_value(
                plans
                    .iter()
                    .filter(|p| seed.as_ref().is_none_or(|s| &p.seed == s))
                    .filter(|p| status.as_ref().is_none_or(|s| &p.status == s))
                    .filter(|p| {
                        outcome
                            .as_ref()
                            .is_none_or(|s| p.outcome.as_ref() == Some(s))
                    })
                    .filter(|p| template.as_ref().is_none_or(|s| &p.template == s))
                    .collect::<Vec<_>>(),
            )
            .map_err(Into::into);
        }
        PlanCommand::Templates => {
            let templates = load_plan_templates(root)?;
            let entries:Vec<_>=templates.as_object().into_iter().flat_map(|m|m.iter()).map(|(name,value)|serde_json::json!({"name":name,"description":value["description"]})).collect();
            return Ok(serde_json::json!({"templates":entries,"count":entries.len()}));
        }
        PlanCommand::Prompt {
            seed_id,
            template,
            domain,
        } => {
            if let Some(domain) = domain.as_deref().filter(|d| !valid_mulch_domain(d)) {
                bail!("invalid domain: {domain}");
            }
            let issues = load(root)?;
            let seed = ensure(&issues, &seed_id)?;
            let plans = read_plans(root)?;
            let inherited = if template.is_none() {
                seed.plan_step_index.and_then(|index| {
                    plans
                        .iter()
                        .find(|p| p.children.contains(&seed_id))
                        .and_then(|p| p.sections["steps"].get(index))
                        .and_then(|step| step["plan_template"].as_str())
                        .map(str::to_owned)
                })
            } else {
                None
            };
            let name = template.or(inherited).unwrap_or_else(|| {
                if seed.issue_type == "bug" {
                    "bug".into()
                } else {
                    "feature".into()
                }
            });
            let templates = load_plan_templates(root)?;
            let t = templates
                .get(&name)
                .ok_or_else(|| anyhow::anyhow!("unknown template: {name}"))?;
            let inferred_domain = infer_plan_domain(root, seed, domain.as_deref());
            let sections: Vec<_> = t["sections"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.iter())
                .map(|(section_name, spec)| {
                    let source = spec["mulch_source"].as_str();
                    let prior_art = inferred_domain
                        .as_deref()
                        .map(|domain| plan_prior_art(root, domain, section_name, source))
                        .unwrap_or_default();
                    serde_json::json!({
                        "name": section_name,
                        "required": spec["required"],
                        "kind": spec["kind"],
                        "prompt": spec["prompt"],
                        "min_length": spec.get("min_length"),
                        "min": spec.get("min"),
                        "item": spec.get("item"),
                        "prior_art": prior_art,
                    })
                })
                .collect();
            let request = serde_json::json!({"seed":seed_id,"template":name,"domain":inferred_domain,"instructions":"Fill every section. Reply with JSON containing template and sections. Use relevant prior_art entries to ground decisions.","sections":sections,"validation":{"all_required_present":true,"min_steps":t["sections"]["steps"]["min"],"min_acceptance":1}});
            return Ok(serde_json::json!({"plan_request":request}));
        }
        PlanCommand::Validate { id } => {
            let plans = read_plans(root)?;
            let p = &plans[resolve_plan(&plans, &id)?];
            validate_plan_input(root, &p.template, &p.sections)
                .map_err(|e| anyhow::anyhow!("plan validation failed: {e}"))?;
            return Ok(serde_json::json!({"valid":true,"plan_id":p.id}));
        }
        other => return run_plan_mutation(root, other).await,
    }
}
fn build_plan_tree(
    plan: &Plan,
    plans: &[Plan],
    issues: &[Issue],
    depth: usize,
    max_depth: usize,
    visited: &mut HashSet<String>,
) -> serde_json::Value {
    let children:Vec<_>=plan.children.iter().filter_map(|cid|issues.iter().find(|i|&i.id==cid).map(|i|serde_json::json!({"id":i.id,"title":i.title,"status":i.status,"adopted":plan.adopted_children.contains(cid)}))).collect();
    let mut children_plans = Vec::new();
    for cid in &plan.children {
        if let Some(sub) = plans
            .iter()
            .filter(|p| &p.seed == cid)
            .max_by(|a, b| a.updated_at.cmp(&b.updated_at))
        {
            if depth >= max_depth {
                children_plans.push(serde_json::json!({"plan_id":sub.id,"truncated":true,"hint":format!("depth limit reached; show {} to drill in",sub.id)}));
            } else if visited.insert(sub.id.clone()) {
                children_plans.push(build_plan_tree(
                    sub,
                    plans,
                    issues,
                    depth + 1,
                    max_depth,
                    visited,
                ));
            }
        }
    }
    serde_json::json!({"plan":plan,"children":children,"children_plans":children_plans})
}
fn plan_templates() -> serde_json::Value {
    serde_json::json!({
        "feature":{"name":"feature","description":"New capability or significant change.","sections":{"context":{"required":true,"kind":"text","min_length":50,"prompt":"Why does this work need to happen?"},"approach":{"required":true,"kind":"text","prompt":"What approach will be used?"},"alternatives":{"required":false,"kind":"list","item":{"name":{"required":true,"kind":"text"},"rejected_because":{"required":true,"kind":"text"}}},"steps":{"required":true,"kind":"steps","min":2,"prompt":"Decompose into ordered implementation steps."},"risks":{"required":false,"kind":"list","item":"text"},"acceptance":{"required":true,"kind":"list","min":1,"item":"text"}}},
        "bug":{"name":"bug","description":"Defect fix.","sections":{"context":{"required":true,"kind":"text","prompt":"What is the defect?"},"reproduction":{"required":true,"kind":"text","min_length":50},"root_cause":{"required":true,"kind":"text","min_length":50},"approach":{"required":true,"kind":"text"},"steps":{"required":true,"kind":"steps","min":1},"acceptance":{"required":true,"kind":"list","min":1,"item":"text"}}},
        "refactor":{"name":"refactor","description":"Structural improvement that preserves behavior.","sections":{"context":{"required":true,"kind":"text"},"behavior_invariant":{"required":true,"kind":"text","min_length":50},"approach":{"required":true,"kind":"text"},"steps":{"required":true,"kind":"steps","min":1},"acceptance":{"required":true,"kind":"list","min":1,"item":"text"}}}
    })
}
fn load_plan_templates(root: &Path) -> Result<serde_json::Value> {
    let mut templates = plan_templates();
    let path = root.join(".seeds/config.yaml");
    if path.exists() {
        let yaml: serde_yaml::Value = serde_yaml::from_slice(&fs::read(path)?)?;
        if let Some(custom) = yaml
            .get("plan_templates")
            .and_then(serde_yaml::Value::as_mapping)
        {
            for (key, value) in custom {
                if let Some(key) = key.as_str() {
                    templates[key] = serde_json::to_value(value)?
                }
            }
        }
    }
    Ok(templates)
}
fn apply_backref(
    existing: Option<&str>,
    plan: &Plan,
    parent_title: &str,
    step: Option<usize>,
) -> String {
    let a = "<!-- seeds:plan-backref:start -->";
    let b = "<!-- seeds:plan-backref:end -->";
    let mut body = format!(
        "{}\n\nParent seed: {} — {}\nPlan template: {}",
        step.map(|i| format!("Step {} of plan {}.", i + 1, plan.id))
            .unwrap_or_else(|| format!("Adopted into plan {}.", plan.id)),
        plan.seed,
        parent_title,
        plan.template
    );
    if let Some(v) = plan.sections["approach"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
    {
        body.push_str(&format!(
            "\nPlan approach: {}",
            v.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(240)
                .collect::<String>()
        ));
    }
    body.push_str(&format!(
        "\n\nRun `seeds plan show {}` for the full plan.",
        plan.id
    ));
    let block = format!("{a}\n{body}\n{b}");
    let old = existing.unwrap_or("");
    if let (Some(s), Some(e)) = (old.find(a), old.find(b)) {
        format!("{}{block}{}", &old[..s], &old[e + b.len()..])
    } else if old.trim().is_empty() {
        block
    } else {
        format!("{block}\n\n{old}")
    }
}
fn strip_backref(existing: Option<String>) -> Option<String> {
    let s = existing?;
    let a = "<!-- seeds:plan-backref:start -->";
    let b = "<!-- seeds:plan-backref:end -->";
    let (Some(i), Some(j)) = (s.find(a), s.find(b)) else {
        return Some(s);
    };
    let before = s[..i].trim_end();
    let after = s[j + b.len()..].trim_start();
    match (before.is_empty(), after.is_empty()) {
        (true, true) => None,
        (true, false) => Some(after.to_owned()),
        (false, true) => Some(before.to_owned()),
        (false, false) => Some(format!("{before}\n\n{after}")),
    }
}
fn validate_plan_object(
    value: &serde_json::Value,
    fields: &serde_json::Map<String, serde_json::Value>,
    path: &str,
) -> Result<()> {
    let object = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("{path} must be an object"))?;
    for (key, spec) in fields {
        if let Some(item) = object.get(key) {
            validate_plan_section_value(item, spec, &format!("{path}.{key}"))?;
        } else if spec["required"].as_bool().unwrap_or(false) {
            bail!("required field missing: {path}.{key}");
        }
    }
    Ok(())
}
fn validate_plan_section_value(
    value: &serde_json::Value,
    spec: &serde_json::Value,
    path: &str,
) -> Result<()> {
    if let Some(kind) = spec["kind"].as_str() {
        match kind {
            "text" => {
                let text = value
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("{path} must be text"))?;
                let min = spec["min_length"].as_u64().unwrap_or(1) as usize;
                if text.chars().count() < min {
                    bail!("{path} is shorter than its minimum");
                }
            }
            "list" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| anyhow::anyhow!("{path} must be an array"))?;
                let min = spec["min"].as_u64().unwrap_or(0) as usize;
                if items.len() < min {
                    bail!("{path} requires at least {min} items");
                }
                match spec.get("item") {
                    Some(serde_json::Value::String(kind)) if kind == "text" => {
                        if items
                            .iter()
                            .any(|item| item.as_str().is_none_or(|s| s.chars().count() < 1))
                        {
                            bail!("{path} items must be non-empty text")
                        }
                    }
                    Some(serde_json::Value::Object(fields)) => {
                        for (index, item) in items.iter().enumerate() {
                            validate_plan_object(item, fields, &format!("{path}.{index}"))?;
                        }
                    }
                    _ => {}
                }
            }
            "steps" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| anyhow::anyhow!("{path} must be an array"))?;
                let min = spec["min"].as_u64().unwrap_or(0) as usize;
                if items.len() < min {
                    bail!("{path} requires at least {min} steps")
                }
            }
            other => bail!("unsupported section kind in template: {other}"),
        }
    } else if let Some(fields) = spec["kind"].as_object() {
        validate_plan_object(value, fields, path)?;
    } else {
        bail!("invalid section schema at {path}")
    }
    Ok(())
}
fn validate_plan_input(root: &Path, template: &str, sections: &serde_json::Value) -> Result<()> {
    let templates = load_plan_templates(root)?;
    let schema = templates
        .get(template)
        .and_then(|v| v.get("sections"))
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("unknown template or invalid schema: {template}"))?;
    let object = sections
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("plan sections must be an object"))?;
    for (key, spec) in schema {
        let required = spec["required"].as_bool().unwrap_or(false);
        let Some(value) = object.get(key) else {
            if required {
                bail!("required section missing: {key}");
            }
            continue;
        };
        validate_plan_section_value(value, spec, &format!("sections.{key}"))?;
    }
    let (steps_key, step_spec) = schema
        .iter()
        .find(|(_, v)| v["kind"] == "steps")
        .ok_or_else(|| anyhow::anyhow!("template has no steps section"))?;
    let steps = object[steps_key].as_array().unwrap();
    let min = step_spec["min"].as_u64().unwrap_or(0) as usize;
    if steps.len() < min {
        bail!("template {template} requires at least {min} steps")
    }
    let mut existing = HashSet::new();
    for (index, step) in steps.iter().enumerate() {
        if step.get("title").is_some_and(|v| v.as_str().is_none()) {
            bail!("step {} title must be text", index + 1);
        }
        if step
            .get("existing_seed")
            .is_some_and(|v| v.as_str().is_none())
        {
            bail!("step {} existing_seed must be text", index + 1);
        }
        let title = step["title"].as_str().filter(|v| !v.trim().is_empty());
        let adopted = step["existing_seed"].as_str().filter(|v| !v.is_empty());
        if title.is_some() == adopted.is_some() {
            bail!(
                "step {} must set exactly one of title or existing_seed",
                index + 1
            )
        }
        if let Some(id) = adopted {
            if !existing.insert(id) {
                bail!("duplicate existing_seed: {id}")
            }
        }
        if adopted.is_some() && step.get("plan_template").is_some() {
            bail!("existing_seed and plan_template are mutually exclusive")
        }
        if let Some(subtemplate) = step.get("plan_template").and_then(|v| v.as_str()) {
            if !templates.get(subtemplate).is_some() {
                bail!("unknown nested plan template: {subtemplate}")
            }
        }
        if step
            .get("plan_template")
            .is_some_and(|v| v.as_str().is_none())
        {
            bail!("plan_template must be a string")
        }
        if step.get("type").is_some_and(|v| v.as_str().is_none()) {
            bail!("step {} type must be text", index + 1);
        }
        if let Some(kind) = step.get("type").and_then(|v| v.as_str()) {
            if !["task", "bug", "feature", "epic"].contains(&kind) {
                bail!("invalid step type: {kind}")
            }
        }
        if step
            .get("priority")
            .is_some_and(|v| v.as_u64().is_none_or(|n| n > 4))
        {
            bail!("step priority must be 0 through 4")
        }
        if let Some(labels) = step.get("labels") {
            if !labels.is_array()
                || labels
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v.as_str().is_none_or(|s| s.trim().is_empty()))
            {
                bail!("step labels must be non-empty strings")
            }
        }
        if let Some(blocks) = step.get("blocks") {
            let mut seen = HashSet::new();
            for raw in blocks
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("step blocks must be an array"))?
            {
                let n = raw
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("blocks entries must be integer step numbers"))?
                    as usize;
                if n == 0 || n > steps.len() || n == index + 1 || !seen.insert(n) {
                    bail!("invalid blocks reference {n} in step {}", index + 1)
                }
            }
        }
    }
    Ok(())
}
async fn run_plan_mutation(root: &Path, command: PlanCommand) -> Result<serde_json::Value> {
    let _lock = FileLock::acquire(
        root.join(".seeds/lock"),
        LockMode::Exclusive,
        Duration::from_secs(5),
    )?;
    recover_plan_transaction(root)?;
    let mut issues = load(root)?;
    let mut plans = read_plans(root)?;
    let now = chrono_like_now();
    let mut decision_request: Option<(String, String, String, String)> = None;
    let data = match command {
        PlanCommand::Create {
            seed_id,
            name,
            template,
        } => {
            let parent = ensure(&issues, &seed_id)?;
            let parent_title = parent.title.clone();
            if parent.plan_id.is_some() || plans.iter().any(|p| p.seed == seed_id) {
                bail!("plan already exists for seed {seed_id}")
            }
            let template = template.unwrap_or_else(|| {
                if parent.issue_type == "bug" {
                    "bug".into()
                } else {
                    "feature".into()
                }
            });
            if !load_plan_templates(root)?.get(&template).is_some() {
                bail!("unknown template: {template}")
            }
            ensure_mut(&mut issues, &seed_id)?.plan_id = Some(plan_id(&plans));
            ensure_mut(&mut issues, &seed_id)?.requires_plan = false;
            let pid = ensure(&issues, &seed_id)?.plan_id.clone().unwrap();
            let p = Plan {
                id: pid.clone(),
                seed: seed_id,
                template,
                name: name.or(Some(parent_title)),
                status: "approved".into(),
                revision: 1,
                sections: serde_json::json!({"steps":[]}),
                children: vec![],
                adopted_children: vec![],
                outcome: None,
                outcome_note: None,
                reviewed_by: None,
                extra: BTreeMap::new(),
                created_at: now.clone(),
                updated_at: now.clone(),
            };
            plans.push(p.clone());
            serde_json::to_value(p)?
        }
        PlanCommand::Adopt {
            plan_id,
            seed_ids,
            at,
            step,
            before,
            after,
        } => {
            let idx = resolve_plan(&plans, &plan_id)?;
            if seed_ids.is_empty()
                || seed_ids.iter().collect::<HashSet<_>>().len() != seed_ids.len()
            {
                bail!("adopt requires distinct seed ids")
            }
            let mut children = plans[idx].children.clone();
            if let Some(i) = step {
                if i == 0 || i > plans[idx].sections["steps"].as_array().map_or(0, Vec::len) {
                    bail!("--step out of range")
                }
            }
            let position_count = usize::from(at.is_some())
                + usize::from(before.is_some())
                + usize::from(after.is_some());
            if position_count > 1 {
                bail!("--at, --before, and --after are mutually exclusive")
            }
            let pos = if let Some(anchor) = before {
                children
                    .iter()
                    .position(|v| v == &anchor)
                    .ok_or_else(|| anyhow::anyhow!("unknown child anchor: {anchor}"))?
                    + 1
            } else if let Some(anchor) = after {
                children
                    .iter()
                    .position(|v| v == &anchor)
                    .ok_or_else(|| anyhow::anyhow!("unknown child anchor: {anchor}"))?
                    + 2
            } else {
                at.unwrap_or(children.len() + 1)
            };
            if pos == 0 || pos > children.len() + 1 {
                bail!("adoption position out of range")
            }
            let mut adopted = plans[idx].adopted_children.clone();
            let parent_title = ensure(&issues, &plans[idx].seed)?.title.clone();
            let plan_snapshot = plans[idx].clone();
            for id in &seed_ids {
                let issue = ensure(&issues, id)?;
                if issue.status == Status::Closed
                    || id == &plans[idx].seed
                    || issue.plan_id.is_some()
                {
                    bail!("seed cannot be adopted: {id}")
                }
            }
            for (offset, id) in seed_ids.iter().enumerate() {
                children.insert(pos - 1 + offset, id.clone());
                adopted.push(id.clone());
                let i = ensure_mut(&mut issues, id)?;
                i.plan_id = Some(plans[idx].id.clone());
                i.plan_step_index = step.map(|s| s - 1);
                i.description = Some(apply_backref(
                    i.description.as_deref(),
                    &plan_snapshot,
                    &parent_title,
                    step.map(|s| s - 1),
                ));
                i.blocks.insert(plans[idx].seed.clone());
                i.updated_at = now.clone();
                ensure_mut(&mut issues, &plans[idx].seed)?
                    .dependencies
                    .insert(id.clone());
            }
            plans[idx].children = children;
            plans[idx].adopted_children = adopted;
            plans[idx].revision += 1;
            plans[idx].updated_at = now;
            if has_cycle(&issues) {
                bail!("adoption would create a dependency cycle")
            }
            serde_json::to_value(&plans[idx])?
        }
        PlanCommand::Release { plan_id, seed_ids } => {
            let idx = resolve_plan(&plans, &plan_id)?;
            if seed_ids.is_empty()
                || seed_ids.iter().collect::<HashSet<_>>().len() != seed_ids.len()
            {
                bail!("release requires distinct seed ids")
            }
            let plan_children = plans[idx].children.clone();
            for id in &seed_ids {
                if id == &plans[idx].seed || !plans[idx].children.contains(id) {
                    bail!("seed is not a child of plan: {id}")
                }
                let i = ensure_mut(&mut issues, id)?;
                i.plan_id = None;
                i.plan_step_index = None;
                i.description = strip_backref(i.description.take());
                i.blocks.remove(&plans[idx].seed);
                i.dependencies
                    .retain(|dependency| !plan_children.contains(dependency));
                i.blocks.retain(|blocked| !plan_children.contains(blocked));
                i.updated_at = now.clone();
                ensure_mut(&mut issues, &plans[idx].seed)?
                    .dependencies
                    .remove(id);
            }
            for other in &plans[idx].children {
                if seed_ids.contains(other) {
                    continue;
                }
                let issue = ensure_mut(&mut issues, other)?;
                for released in &seed_ids {
                    issue.dependencies.remove(released);
                    issue.blocks.remove(released);
                }
            }
            plans[idx].children.retain(|id| !seed_ids.contains(id));
            plans[idx]
                .adopted_children
                .retain(|id| !seed_ids.contains(id));
            plans[idx].revision += 1;
            plans[idx].updated_at = now;
            serde_json::to_value(&plans[idx])?
        }
        PlanCommand::Reorder { plan_id, seed_ids } => {
            let idx = resolve_plan(&plans, &plan_id)?;
            let mut a = plans[idx].children.clone();
            let mut b = seed_ids.clone();
            a.sort();
            b.sort();
            if a != b || seed_ids.iter().collect::<HashSet<_>>().len() != seed_ids.len() {
                bail!("reorder must list every child exactly once")
            }
            plans[idx].children = seed_ids;
            plans[idx].revision += 1;
            plans[idx].updated_at = now;
            serde_json::to_value(&plans[idx])?
        }
        PlanCommand::Show { .. }
        | PlanCommand::List { .. }
        | PlanCommand::Templates
        | PlanCommand::Prompt { .. }
        | PlanCommand::Validate { .. } => unreachable!(),
        PlanCommand::Submit {
            seed_id,
            plan,
            name,
            overwrite,
            record_decision,
            domain,
        } => {
            if let Some(domain) = domain.as_deref().filter(|d| !valid_mulch_domain(d)) {
                bail!("invalid domain: {domain}");
            }
            let parent_title = ensure(&issues, &seed_id)?.title.clone();
            let raw = if plan == Path::new("-") {
                use std::io::Read;
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s)?;
                s
            } else {
                fs::read_to_string(plan)?
            };
            let input: serde_json::Value = serde_json::from_str(&raw)?;
            let default_template = if ensure(&issues, &seed_id)?.issue_type == "bug" {
                "bug"
            } else {
                "feature"
            };
            let template = input["template"]
                .as_str()
                .unwrap_or(default_template)
                .to_owned();
            let sections = input["sections"].clone();
            validate_plan_input(root, &template, &sections)?;
            let steps = sections
                .as_object()
                .unwrap()
                .get("steps")
                .and_then(|v| v.as_array())
                .ok_or_else(|| anyhow::anyhow!("plan sections.steps must be an array"))?;
            let existing_idx = plans.iter().position(|p| p.seed == seed_id);
            if existing_idx.is_some() && !overwrite {
                bail!("plan already exists; use --overwrite")
            }
            let previous = existing_idx.map(|i| plans[i].clone());
            let id = existing_idx
                .map(|i| plans[i].id.clone())
                .unwrap_or_else(|| plan_id(&plans));
            let mut final_children = Vec::new();
            let mut adopted_children = Vec::new();
            let mut step_ids = Vec::new();
            let mut reused = HashSet::new();
            for (n, step) in steps.iter().enumerate() {
                if let Some(existing) = step["existing_seed"].as_str() {
                    let issue = ensure(&issues, existing)?;
                    if issue.status == Status::Closed
                        || existing == seed_id
                        || issue.plan_id.as_ref().is_some_and(|x| x != &id)
                    {
                        bail!("invalid existing_seed at step {}: {existing}", n + 1)
                    }
                    step_ids.push(existing.to_owned());
                    final_children.push(existing.to_owned());
                    adopted_children.push(existing.to_owned());
                    continue;
                }
                let title = step["title"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("step title is required"))?
                    .to_owned();
                if let Some(old) = &previous {
                    if let Some(issue) = old
                        .children
                        .iter()
                        .filter(|cid| !reused.contains(*cid))
                        .filter_map(|cid| issues.iter().find(|i| &i.id == cid))
                        .find(|issue| issue.title == title)
                    {
                        reused.insert(issue.id.clone());
                        if old.adopted_children.contains(&issue.id) {
                            adopted_children.push(issue.id.clone())
                        }
                        step_ids.push(issue.id.clone());
                        final_children.push(issue.id.clone());
                        continue;
                    }
                }
                let child_id = next_id(root, &issues)?;
                issues.push(Issue {
                    id: child_id.clone(),
                    title,
                    status: Status::Open,
                    priority: step["priority"].as_u64().unwrap_or(2) as u8,
                    issue_type: step["type"].as_str().unwrap_or("task").into(),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                    closed_at: None,
                    assignee: None,
                    description: None,
                    plan_id: if step.get("plan_template").is_some() {
                        None
                    } else {
                        Some(id.clone())
                    },
                    plan_step_index: Some(n),
                    requires_plan: step.get("plan_template").is_some(),
                    close_reason: None,
                    discovered_from: Some(seed_id.clone()),
                    labels: step["labels"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str())
                        .map(|v| v.trim().to_lowercase())
                        .filter(|v| !v.is_empty())
                        .collect(),
                    dependencies: BTreeSet::new(),
                    blocks: BTreeSet::new(),
                    extra: BTreeMap::new(),
                });
                step_ids.push(child_id.clone());
                final_children.push(child_id)
            }
            if let Some(old) = &previous {
                for child_id in &old.children {
                    if let Ok(child) = ensure_mut(&mut issues, child_id) {
                        child.blocks.remove(&seed_id);
                        for other in &old.children {
                            if other != child_id {
                                child.blocks.remove(other);
                                child.dependencies.remove(other);
                            }
                        }
                    }
                    if let Ok(parent) = ensure_mut(&mut issues, &seed_id) {
                        parent.dependencies.remove(child_id);
                    }
                }
            }
            for (n, step) in steps.iter().enumerate() {
                let source = &step_ids[n];
                for value in step["blocks"].as_array().into_iter().flatten() {
                    let target = value.as_u64().unwrap() as usize;
                    let target_id = &step_ids[target - 1];
                    ensure_mut(&mut issues, target_id)?
                        .dependencies
                        .insert(source.clone());
                    ensure_mut(&mut issues, source)?
                        .blocks
                        .insert(target_id.clone());
                }
            }
            let plan_key = id.clone();
            let parent = ensure_mut(&mut issues, &seed_id)?;
            parent.plan_id = Some(plan_key.clone());
            parent.requires_plan = false;
            parent.updated_at = now.clone();
            let p = Plan {
                id,
                seed: seed_id.clone(),
                template,
                name: name
                    .or_else(|| input["name"].as_str().map(str::to_owned))
                    .or_else(|| previous.as_ref().and_then(|p| p.name.clone()))
                    .or(Some(parent_title.clone())),
                status: previous
                    .as_ref()
                    .map(|p| p.status.clone())
                    .unwrap_or_else(|| "approved".into()),
                revision: previous.as_ref().map_or(1, |p| p.revision + 1),
                sections: sections.clone(),
                children: final_children,
                adopted_children,
                outcome: previous.as_ref().and_then(|p| p.outcome.clone()),
                outcome_note: previous.as_ref().and_then(|p| p.outcome_note.clone()),
                reviewed_by: previous.as_ref().and_then(|p| p.reviewed_by.clone()),
                extra: previous
                    .as_ref()
                    .map(|p| p.extra.clone())
                    .unwrap_or_default(),
                created_at: previous
                    .as_ref()
                    .map(|p| p.created_at.clone())
                    .unwrap_or_else(|| now.clone()),
                updated_at: now.clone(),
            };
            if record_decision {
                let inferred =
                    infer_plan_domain(root, ensure(&issues, &seed_id)?, domain.as_deref());
                if let Some(inferred) = inferred {
                    decision_request = Some((
                        inferred,
                        p.id.clone(),
                        parent_title.clone(),
                        p.sections["approach"].as_str().unwrap_or("").to_owned(),
                    ));
                } else {
                    eprintln!("warning: no Mulch domain inferred; skipping --record-decision");
                }
            }
            for (n, child_id) in step_ids.iter().enumerate() {
                let child = ensure_mut(&mut issues, child_id)?;
                child.plan_id = if steps[n].get("plan_template").is_some() {
                    None
                } else {
                    Some(plan_key.clone())
                };
                child.plan_step_index = Some(n);
                child.requires_plan = steps[n].get("plan_template").is_some();
                child.description = Some(apply_backref(
                    child.description.as_deref(),
                    &p,
                    &parent_title,
                    Some(n),
                ));
                if let Some(labels) = steps[n]["labels"].as_array() {
                    for label in labels.iter().filter_map(|v| v.as_str()) {
                        child.labels.insert(label.trim().to_lowercase());
                    }
                }
                child.blocks.insert(seed_id.clone());
                child.updated_at = now.clone();
                ensure_mut(&mut issues, &seed_id)?
                    .dependencies
                    .insert(child_id.clone());
            }
            for (n, step) in steps.iter().enumerate() {
                for raw in step["blocks"].as_array().into_iter().flatten() {
                    let target = raw.as_u64().unwrap() as usize - 1;
                    let source_id = &step_ids[n];
                    let target_id = &step_ids[target];
                    ensure_mut(&mut issues, source_id)?
                        .blocks
                        .insert(target_id.clone());
                    ensure_mut(&mut issues, target_id)?
                        .dependencies
                        .insert(source_id.clone());
                }
            }
            if let Some(old) = previous {
                for child_id in old.children {
                    if p.children.contains(&child_id) {
                        continue;
                    }
                    let child = ensure_mut(&mut issues, &child_id)?;
                    child.plan_step_index = None;
                    child.blocks.remove(&seed_id);
                    ensure_mut(&mut issues, &seed_id)?
                        .dependencies
                        .remove(&child_id);
                }
            }
            if has_cycle(&issues) {
                bail!("plan dependencies would create a cycle")
            }
            if let Some(i) = existing_idx {
                plans[i] = p.clone()
            } else {
                plans.push(p.clone())
            }
            serde_json::to_value(p)?
        }
        PlanCommand::Outcome { id, result, note } => {
            let i = resolve_plan(&plans, &id)?;
            plans[i].outcome = Some(result);
            if let Some(note) = note {
                plans[i].outcome_note = Some(note);
            }
            plans[i].updated_at = now;
            serde_json::to_value(&plans[i])?
        }
        PlanCommand::Review { id, by } => {
            let i = resolve_plan(&plans, &id)?;
            plans[i].reviewed_by = Some(by);
            plans[i].updated_at = now;
            serde_json::to_value(&plans[i])?
        }
        PlanCommand::Edit {
            id,
            name,
            section,
            step,
            title,
            priority,
            issue_type,
        } => {
            let i = resolve_plan(&plans, &id)?;
            if name.is_none() && section.is_none() && step.is_none() {
                bail!("plan edit requires --name, --section, or --step")
            }
            if step.is_none() && (title.is_some() || priority.is_some() || issue_type.is_some()) {
                bail!("--title, --priority, and --type require --step")
            }
            if step.is_some() && title.is_none() && priority.is_none() && issue_type.is_none() {
                bail!("--step requires --title, --priority, or --type")
            }
            let refresh_backrefs = section
                .as_ref()
                .is_some_and(|pair| pair.first().is_some_and(|name| name == "approach"));
            if let Some(v) = name {
                plans[i].name = Some(v)
            }
            if let Some(pair) = section {
                let template_schema = load_plan_templates(root)?;
                if template_schema[&plans[i].template]["sections"][&pair[0]]["kind"] != "text" {
                    bail!("section is not a text section: {}", pair[0])
                }
                let sections = plans[i]
                    .sections
                    .as_object_mut()
                    .ok_or_else(|| anyhow::anyhow!("sections is not object"))?;
                if !sections.contains_key(&pair[0]) {
                    bail!("unknown section: {}", pair[0])
                }
                sections.insert(pair[0].clone(), serde_json::Value::String(pair[1].clone()));
            }
            if let Some(n) = step {
                let si = n
                    .checked_sub(1)
                    .ok_or_else(|| anyhow::anyhow!("step must be positive"))?;
                let cid = plans[i].children.get(si).cloned();
                let steps = plans[i].sections["steps"]
                    .as_array_mut()
                    .ok_or_else(|| anyhow::anyhow!("plan has no steps section"))?;
                let s = steps
                    .get_mut(si)
                    .ok_or_else(|| anyhow::anyhow!("step out of range"))?;
                if let Some(v) = title {
                    s["title"] = v.clone().into();
                    if let Some(cid) = &cid {
                        ensure_mut(&mut issues, cid)?.title = v;
                    }
                }
                if let Some(v) = priority {
                    s["priority"] = v.into();
                    if let Some(cid) = &cid {
                        ensure_mut(&mut issues, cid)?.priority = v;
                    }
                }
                if let Some(v) = issue_type {
                    s["type"] = v.clone().into();
                    if let Some(cid) = &cid {
                        ensure_mut(&mut issues, cid)?.issue_type = v;
                    }
                }
            }
            if refresh_backrefs {
                let snapshot = plans[i].clone();
                let parent_title = ensure(&issues, &snapshot.seed)?.title.clone();
                for cid in &snapshot.children {
                    let child = ensure_mut(&mut issues, cid)?;
                    child.description = Some(apply_backref(
                        child.description.as_deref(),
                        &snapshot,
                        &parent_title,
                        child.plan_step_index,
                    ));
                }
            }
            plans[i].revision += 1;
            plans[i].updated_at = now;
            serde_json::to_value(&plans[i])?
        }
    };
    persist_plan_transaction(root, &issues, &plans).await?;
    drop(_lock);
    if let Some((domain, plan_id, title, approach)) = decision_request {
        record_plan_decision(root, &domain, &plan_id, &title, &approach);
    }
    Ok(data)
}

fn record_plan_decision(root: &Path, domain: &str, plan_id: &str, title: &str, approach: &str) {
    let result = std::process::Command::new("mulch")
        .args([
            "record",
            domain,
            "--type",
            "decision",
            "--title",
            title,
            "--rationale",
            approach,
            "--evidence-seeds",
            plan_id,
            "--format",
            "json",
        ])
        .current_dir(root)
        .output();
    match result {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            let detail = String::from_utf8_lossy(&output.stderr);
            eprintln!(
                "warning: mulch record failed{}",
                detail
                    .lines()
                    .next()
                    .map(|line| format!(": {line}"))
                    .unwrap_or_default()
            );
        }
        Err(error) => {
            eprintln!("warning: mulch not available; skipping --record-decision ({error})")
        }
    }
}

fn add_dependency(v: &mut Vec<Issue>, id: &str, blocked_by_id: &str) -> Result<()> {
    ensure(v, id)?;
    ensure(v, blocked_by_id)?;
    if id == blocked_by_id {
        bail!("dependency cycle");
    }
    ensure_mut(v, id)?
        .dependencies
        .insert(blocked_by_id.to_string());
    let now = chrono_like_now();
    let blocked = ensure_mut(v, blocked_by_id)?;
    blocked.blocks.insert(id.to_string());
    blocked.updated_at = now.clone();
    ensure_mut(v, id)?.updated_at = now;
    if has_cycle(v) {
        ensure_mut(v, id)?.dependencies.remove(blocked_by_id);
        let blocked = ensure_mut(v, blocked_by_id)?;
        blocked.blocks.remove(id);
        bail!("dependency cycle");
    }
    Ok(())
}

fn remove_dependency(v: &mut Vec<Issue>, id: &str, blocked_by_id: &str) -> Result<()> {
    ensure_mut(v, id)?.dependencies.remove(blocked_by_id);
    let now = chrono_like_now();
    let blocked = ensure_mut(v, blocked_by_id)?;
    blocked.blocks.remove(id);
    blocked.updated_at = now.clone();
    ensure_mut(v, id)?.updated_at = now;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    track: usize,
    issues: Vec<Issue>,
}

fn compute_tracks(issues: &[Issue]) -> Vec<Track> {
    let open_ids: BTreeSet<&str> = issues
        .iter()
        .filter(|i| i.status != Status::Closed)
        .map(|i| i.id.as_str())
        .collect();
    let mut adj: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for id in &open_ids {
        adj.entry(*id).or_default();
    }
    for issue in issues.iter().filter(|i| i.status != Status::Closed) {
        for dep in &issue.dependencies {
            if open_ids.contains(dep.as_str()) {
                adj.entry(issue.id.as_str())
                    .or_default()
                    .insert(dep.as_str());
                adj.entry(dep.as_str())
                    .or_default()
                    .insert(issue.id.as_str());
            }
        }
    }
    let by_id: BTreeMap<&str, &Issue> = issues.iter().map(|i| (i.id.as_str(), i)).collect();
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut tracks = Vec::new();
    for &start in &open_ids {
        if !visited.insert(start) {
            continue;
        }
        let mut stack = vec![start];
        let mut component = Vec::new();
        while let Some(node) = stack.pop() {
            if let Some(issue) = by_id.get(node) {
                if is_ready(issue, issues) {
                    component.push((*issue).clone());
                }
            }
            if let Some(neighbors) = adj.get(node) {
                for &next in neighbors {
                    if visited.insert(next) {
                        stack.push(next);
                    }
                }
            }
        }
        if !component.is_empty() {
            component.sort_by(|a, b| a.priority.cmp(&b.priority).then(a.id.cmp(&b.id)));
            tracks.push(Track {
                track: tracks.len() + 1,
                issues: component,
            });
        }
    }
    tracks
}

struct DiffReport {
    added: Vec<Issue>,
    removed: Vec<Issue>,
    changed: Vec<serde_json::Value>,
}

fn compute_diff(baseline: &[Issue], current: &[Issue]) -> Result<DiffReport> {
    let base_map: BTreeMap<&str, &Issue> = baseline.iter().map(|i| (i.id.as_str(), i)).collect();
    let curr_map: BTreeMap<&str, &Issue> = current.iter().map(|i| (i.id.as_str(), i)).collect();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();

    for (id, issue) in &curr_map {
        match base_map.get(id) {
            None => added.push((*issue).clone()),
            Some(old) => {
                let old_val = serde_json::to_value(old)?;
                let new_val = serde_json::to_value(issue)?;
                if old_val != new_val {
                    let deps_added: Vec<&String> =
                        issue.dependencies.difference(&old.dependencies).collect();
                    let deps_removed: Vec<&String> =
                        old.dependencies.difference(&issue.dependencies).collect();
                    changed.push(serde_json::json!({
                        "id": id,
                        "title": issue.title,
                        "dependenciesAdded": deps_added,
                        "dependenciesRemoved": deps_removed,
                    }));
                }
            }
        }
    }
    for (id, issue) in &base_map {
        if !curr_map.contains_key(id) {
            removed.push((*issue).clone());
        }
    }
    Ok(DiffReport {
        added,
        removed,
        changed,
    })
}
const DATA: &str = ".seeds/issues.jsonl";
fn chrono_like_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
fn load(root: &Path) -> Result<Vec<Issue>> {
    if root.join(".seeds/plan-transaction.json").exists() {
        bail!("a plan transaction needs recovery; run a Seeds mutation first")
    }
    let data_path = root.join(DATA);
    if !data_path.exists() {
        return Ok(vec![]);
    }
    let mut r = jsonl::open_jsonl(&data_path)?;
    let mut v = vec![];
    while let Some(i) = r.read_next::<Issue>()? {
        v.push(i)
    }
    dedupe(&mut v);
    Ok(v)
}
fn dedupe(issues: &mut Vec<Issue>) {
    let mut seen = HashSet::new();
    issues.reverse();
    issues.retain(|issue| seen.insert(issue.id.clone()));
    issues.reverse();
}
async fn load_indexed(root: &Path) -> Result<Vec<Issue>> {
    let seeds_dir = root.join(".seeds");
    fs::create_dir_all(&seeds_dir)?;
    let _lock = FileLock::acquire(
        seeds_dir.join("lock"),
        LockMode::Exclusive,
        Duration::from_secs(5),
    )?;
    refresh(root).await?;
    let path = seeds_dir.join("index.db");
    let db = index::DbHandle::open(&path).await?;
    let conn = db.connect()?;
    let mut records = conn.query("SELECT content FROM records", ()).await?;
    let mut issues = Vec::new();
    while let Some(row) = records.next().await? {
        issues.push(serde_json::from_str(&row.get::<String>(0)?)?);
    }
    Ok(issues)
}
async fn mutate(
    root: &Path,
    f: impl FnOnce(&mut Vec<Issue>) -> Result<serde_json::Value>,
) -> Result<serde_json::Value> {
    let seeds_dir = root.join(".seeds");
    fs::create_dir_all(&seeds_dir)?;
    let _lock = FileLock::acquire(
        seeds_dir.join("lock"),
        LockMode::Exclusive,
        Duration::from_secs(5),
    )?;
    recover_plan_transaction(root)?;
    let mut v = load(root)?;
    let out = f(&mut v)?;
    dedupe(&mut v);
    jsonl::atomic_write_jsonl(root.join(DATA), &v)?;
    refresh(root).await?;
    Ok(out)
}
async fn refresh(root: &Path) -> Result<()> {
    let seeds_dir = root.join(".seeds");
    fs::create_dir_all(&seeds_dir)?;
    let rows = load(root)?
        .iter()
        .map(|issue| {
            Ok(index::SourceRecord {
                id: issue.id.clone(),
                content: serde_json::to_string(issue)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let source = seeds_dir.join("index.db.source.jsonl");
    let mut source_bytes = Vec::new();
    for row in &rows {
        serde_json::to_writer(&mut source_bytes, row)?;
        source_bytes.push(b'\n');
    }
    if fs::read(&source).ok().as_deref() != Some(source_bytes.as_slice()) {
        jsonl::atomic_write_jsonl(&source, &rows)?;
    }
    let (db, _) = index::rebuild_if_changed_with_schema_version(
        seeds_dir.join("index.db"),
        &[index::Source { path: source }],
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
#[derive(Debug)]
struct IssueNotFound(String);

impl std::fmt::Display for IssueNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "issue not found: {}", self.0)
    }
}

impl std::error::Error for IssueNotFound {}

fn ensure<'a>(v: &'a [Issue], id: &str) -> Result<&'a Issue> {
    v.iter()
        .find(|i| i.id == id)
        .ok_or_else(|| anyhow::Error::new(IssueNotFound(id.to_owned())))
}
fn ensure_mut<'a>(v: &'a mut [Issue], id: &str) -> Result<&'a mut Issue> {
    v.iter_mut()
        .find(|i| i.id == id)
        .ok_or_else(|| anyhow::Error::new(IssueNotFound(id.to_owned())))
}
#[derive(Serialize, Deserialize)]
struct Config {
    project: String,
}
fn next_id(root: &Path, v: &[Issue]) -> Result<String> {
    let config_path = root.join(".seeds/config.yaml");
    let project = if config_path.exists() {
        serde_yaml::from_str::<Config>(&fs::read_to_string(&config_path)?)?.project
    } else {
        root.file_name()
            .and_then(|v| v.to_str())
            .unwrap_or("seeds")
            .to_owned()
    };
    if project.is_empty()
        || !project
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("invalid project name in .seeds/config.yaml");
    }
    for _ in 0..100 {
        let mut bytes = [0u8; 3];
        getrandom::fill(&mut bytes)
            .map_err(|e| anyhow::anyhow!("random ID generation failed: {e}"))?;
        let id = format!(
            "{}-{:02x}{:02x}{:02x}",
            project, bytes[0], bytes[1], bytes[2]
        );
        if !v.iter().any(|i| i.id == id) {
            return Ok(id);
        }
    }
    bail!("unable to generate a unique issue ID")
}
fn is_ready(i: &Issue, v: &[Issue]) -> bool {
    i.status == Status::Open
        && (!i.requires_plan || i.plan_id.is_some())
        && i.dependencies.iter().all(|d| {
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
fn find_cycles(issues: &[Issue]) -> Vec<Vec<String>> {
    fn visit(
        start: &str,
        id: &str,
        issues: &[Issue],
        path: &mut Vec<String>,
        cycles: &mut BTreeSet<Vec<String>>,
    ) {
        if id == start && !path.is_empty() {
            cycles.insert(path.clone());
            return;
        }
        if id < start || path.iter().any(|node| node == id) {
            return;
        }
        if let Some(issue) = issues.iter().find(|issue| issue.id == id) {
            path.push(id.to_owned());
            for dep in &issue.dependencies {
                visit(start, dep, issues, path, cycles);
            }
            path.pop();
        }
    }
    let mut cycles = BTreeSet::new();
    for issue in issues {
        visit(&issue.id, &issue.id, issues, &mut Vec::new(), &mut cycles);
    }
    cycles.into_iter().collect()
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
#[derive(Debug)]
struct ClaimConflict(String);

impl std::fmt::Display for ClaimConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ClaimConflict {}

fn human_field(key: &str, value: &serde_json::Value) -> String {
    let text = value_to_string(value);
    if key == "status" {
        let icon = match text.as_str() {
            "open" => Some(Icon::Info),
            "in_progress" => Some(Icon::Active),
            "closed" => Some(Icon::Done),
            _ => None,
        };
        if let Some(icon) = icon {
            return format!("{icon} {text}");
        }
    }
    text
}

fn print_data_human(view: &str, value: &serde_json::Value) {
    println!("{}", Style::for_stdout().heading(view));
    if view == "Prime" {
        if let Some(primer) = value.get("primer").and_then(serde_json::Value::as_str) {
            println!("{primer}");
        }
        if let Some(summary) = value.get("summary").and_then(serde_json::Value::as_object) {
            let fields: Vec<(String, String)> = summary
                .iter()
                .map(|(k, v)| (k.clone(), human_field(k, v)))
                .collect();
            let fields: Vec<(&str, &str)> = fields
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            println!("{}", ui::sections(&[("Summary", &fields)]));
        }
        return;
    }
    if view == "Tracks" {
        let tracks = value["tracks"].as_array().cloned().unwrap_or_default();
        for track in &tracks {
            let num = track["track"].as_u64().unwrap_or(0);
            println!("Track {num}:");
            if let Some(items) = track["issues"].as_array() {
                let rows: Vec<Vec<String>> = items
                    .iter()
                    .map(|item| {
                        ["id", "title", "priority", "type"]
                            .iter()
                            .map(|k| item.get(k).map_or_else(String::new, |v| human_field(k, v)))
                            .collect()
                    })
                    .collect();
                println!("{}", ui::table(&["ID", "Title", "Priority", "Type"], &rows));
            }
        }
        return;
    }
    if view == "Kanban" {
        for (col, label) in [
            ("open", "Open"),
            ("in_progress", "In Progress"),
            ("blocked", "Blocked"),
            ("closed", "Closed"),
        ] {
            let items = value[col].as_array().cloned().unwrap_or_default();
            println!("{label} ({}):", items.len());
            if !items.is_empty() {
                let rows: Vec<Vec<String>> = items
                    .iter()
                    .map(|item| {
                        ["id", "title", "priority", "type"]
                            .iter()
                            .map(|k| item.get(k).map_or_else(String::new, |v| human_field(k, v)))
                            .collect()
                    })
                    .collect();
                println!("{}", ui::table(&["ID", "Title", "Priority", "Type"], &rows));
            }
        }
        return;
    }
    if view == "Diff" {
        let git_ref = value["ref"].as_str().unwrap_or("HEAD");
        let added = value["added"].as_array().map_or(0, Vec::len);
        let removed = value["removed"].as_array().map_or(0, Vec::len);
        let changed = value["changed"].as_array().map_or(0, Vec::len);
        println!("Diff against {git_ref}: +{added} added, -{removed} removed, ~{changed} changed");
        return;
    }
    if let Some(dot) = value.get("dot").and_then(serde_json::Value::as_str) {
        print!("{dot}");
    } else if view == "Graph" && value.get("nodes").is_some() {
        let nodes = value["nodes"].as_array().cloned().unwrap_or_default();
        let rows: Vec<_> = nodes
            .iter()
            .map(|node| {
                ["id", "title", "status"]
                    .iter()
                    .map(|key| {
                        node.get(key)
                            .map_or_else(String::new, |value| human_field(key, value))
                    })
                    .collect()
            })
            .collect();
        println!("{}", ui::table(&["ID", "Title", "Status"], &rows));
        if let Some(edges) = value["edges"].as_array() {
            for edge in edges {
                println!(
                    "{} -> {}",
                    value_to_string(&edge["source"]),
                    value_to_string(&edge["target"])
                );
            }
        }
    } else if let Some(items) = value.as_array() {
        if items.iter().all(|item| item.is_string()) {
            for item in items {
                println!("{}", value_to_string(item));
            }
            return;
        }
        let (keys, headers): (&[&str], &[&str]) = if view == "Triage" {
            (
                &["id", "title", "priority", "score", "criticalPathLength"],
                &["ID", "Title", "Priority", "Score", "Critical path"],
            )
        } else {
            (
                &["id", "title", "status", "priority", "type"],
                &["ID", "Title", "Status", "Priority", "Type"],
            )
        };
        let rows: Vec<Vec<String>> = items
            .iter()
            .map(|item| {
                keys.iter()
                    .map(|key| {
                        item.get(key)
                            .map_or_else(String::new, |value| human_field(key, value))
                    })
                    .collect()
            })
            .collect();
        println!("{}", ui::table(headers, &rows));
    } else if let Some(object) = value.as_object() {
        let fields: Vec<(String, String)> = object
            .iter()
            .map(|(key, value)| (key.clone(), human_field(key, value)))
            .collect();
        let fields: Vec<(&str, &str)> = fields
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        println!("{}", ui::sections(&[(view, &fields)]));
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
            plan_id: None,
            plan_step_index: None,
            requires_plan: false,
            close_reason: None,
            discovered_from: None,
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
    fn reports_overlapping_cycles() {
        let v = vec![
            issue("a", &["b", "c"], Status::Open),
            issue("b", &["a"], Status::Open),
            issue("c", &["a"], Status::Open),
        ];
        assert_eq!(find_cycles(&v), vec![vec!["a", "b"], vec!["a", "c"]]);
    }
    #[test]
    fn graph_metrics_rank_long_dependency_paths() {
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

    #[test]
    fn tracks_partition_disjoint_ready_components() {
        let mut a1 = issue("sd-1", &[], Status::Open);
        a1.blocks.insert("sd-2".into());
        let a2 = issue("sd-2", &["sd-1"], Status::Open);
        let b1 = issue("sd-3", &[], Status::Open);
        let tracks = compute_tracks(&[a1, a2, b1]);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].issues.len(), 1);
        assert_eq!(tracks[0].issues[0].id, "sd-1");
        assert_eq!(tracks[1].issues.len(), 1);
        assert_eq!(tracks[1].issues[0].id, "sd-3");
    }

    #[test]
    fn diff_reports_added_removed_and_changed() {
        let old = vec![
            issue("sd-1", &[], Status::Open),
            issue("sd-2", &[], Status::Open),
        ];
        let mut new_1 = issue("sd-1", &["sd-3"], Status::Open);
        new_1.title = "updated".into();
        let new_3 = issue("sd-3", &[], Status::Open);
        let diff = compute_diff(&old, &[new_1, new_3]).unwrap();
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.added[0].id, "sd-3");
        assert_eq!(diff.removed.len(), 1);
        assert_eq!(diff.removed[0].id, "sd-2");
        assert_eq!(diff.changed.len(), 1);
        assert_eq!(diff.changed[0]["id"], "sd-1");
    }
}
