use rhizome::lock::{FileLock, LockMode};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{Duration, SystemTime},
};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("seeds-cli-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn seeds(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_seeds"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn toon_format_is_accepted_by_cli() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    assert!(
        sandbox
            .seeds(&["--json", "create", "--title", "toon issue"])
            .status
            .success()
    );

    let output = sandbox.seeds(&["--format", "toon", "list"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("toon issue"));
    let toon = String::from_utf8_lossy(&output.stdout);
    assert!(toon.contains("ok: true"));
    assert!(toon.contains("data:"));
    assert!(!toon.contains("┌"));
}

#[test]
fn binary_name_and_supported_completions_are_exposed() {
    let sandbox = Sandbox::new();
    let help = sandbox.seeds(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: seeds"));

    for shell in ["bash", "zsh", "fish", "nushell", "powershell"] {
        let output = sandbox.seeds(&["completions", shell]);
        assert!(
            output.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.stdout.is_empty(), "{shell} completion was empty");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("seeds"),
            "{shell} completion does not mention seeds"
        );
    }
}

#[test]
fn doctor_reports_initialized_store_health() {
    let sandbox = Sandbox::new();
    let init = sandbox.seeds(&["init"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );

    let output = sandbox.seeds(&["--json", "doctor"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["data"]["storeRootExists"], true);
    assert_eq!(report["data"]["lockWritable"], true);
    assert_eq!(report["data"]["indexFresh"], true);
    assert_eq!(report["data"]["schemaVersion"], 1);
}

#[test]
fn corrupt_index_database_is_rebuilt_on_mutation() {
    let sandbox = Sandbox::new();
    let init = sandbox.seeds(&["init"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    fs::write(sandbox.0.join(".seeds/index.db"), b"corrupt database bytes").unwrap();

    let created = sandbox.seeds(&["--json", "create", "--title", "recovered issue"]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let listed = sandbox.seeds(&["--json", "list"]);
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let response: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(response["data"][0]["title"], "recovered issue");
}

#[test]
fn mutation_fails_when_another_process_holds_the_store_lock() {
    let sandbox = Sandbox::new();
    let init = sandbox.seeds(&["init"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let _lock = FileLock::acquire(
        sandbox.0.join(".seeds/lock"),
        LockMode::Exclusive,
        Duration::from_secs(1),
    )
    .unwrap();

    let output = sandbox.seeds(&["create", "--title", "blocked issue"]);
    assert!(!output.status.success());
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("timed out"),
        "unexpected response: {response}"
    );
    assert!(
        fs::read(sandbox.0.join(".seeds/issues.jsonl"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn upstream_jsonl_ingests_and_mutations_preserve_schema_and_rebuild_index() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.0.join(".seeds")).unwrap();
    fs::write(
        sandbox.0.join(".seeds/issues.jsonl"),
        include_str!("fixtures/upstream-issue.jsonl"),
    )
    .unwrap();

    let init = sandbox.seeds(&["init"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let created = sandbox.seeds(&[
        "--json",
        "create",
        "--title",
        "new issue",
        "--labels",
        "rust",
    ]);
    assert!(created.status.success());
    assert!(
        sandbox
            .seeds(&["list", "--status", "open"])
            .status
            .success()
    );
    assert!(sandbox.seeds(&["show", "seeds-0tk"]).status.success());
    assert!(
        sandbox
            .seeds(&[
                "update",
                "seeds-0tk",
                "--status",
                "in-progress",
                "--priority",
                "1"
            ])
            .status
            .success()
    );
    let second = String::from_utf8(created.stdout).unwrap();
    let id: String = serde_json::from_str::<serde_json::Value>(&second).unwrap()["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        sandbox
            .seeds(&["dep", "add", &id, "seeds-0tk"])
            .status
            .success()
    );
    assert!(
        sandbox
            .seeds(&["dep", "rm", &id, "seeds-0tk"])
            .status
            .success()
    );
    assert!(
        sandbox
            .seeds(&["dep", "add", &id, "seeds-0tk"])
            .status
            .success()
    );
    assert!(
        sandbox
            .seeds(&["label", "add", &id, "triage"])
            .status
            .success()
    );
    assert!(
        sandbox
            .seeds(&["label", "rm", &id, "triage"])
            .status
            .success()
    );
    assert!(
        sandbox
            .seeds(&["label", "add", &id, "triage"])
            .status
            .success()
    );
    assert!(sandbox.seeds(&["triage"]).status.success());
    assert!(sandbox.seeds(&["graph"]).status.success());
    assert!(sandbox.seeds(&["close", "seeds-0tk"]).status.success());
    assert!(
        !sandbox
            .seeds(&["dep", "add", "seeds-0tk", &id])
            .status
            .success()
    );

    let rows = fs::read_to_string(sandbox.0.join(".seeds/issues.jsonl")).unwrap();
    let upstream: serde_json::Value = serde_json::from_str(rows.lines().next().unwrap()).unwrap();
    assert_eq!(upstream["type"], "task");
    assert!(upstream["createdAt"].is_string());
    assert!(upstream["updatedAt"].is_string());
    assert_eq!(
        upstream["closeReason"],
        "Infrastructure files created: version-bump.ts (atomic semver bump with rollback), CHANGELOG.md (Keep a Changelog), README.md (comprehensive project docs)"
    );
    assert!(sandbox.0.join(".seeds/index.db").exists());
    let indexed = sandbox.seeds(&["--json", "show", "seeds-0tk"]);
    let indexed: serde_json::Value = serde_json::from_slice(&indexed.stdout).unwrap();
    assert_eq!(indexed["data"]["id"], "seeds-0tk");
}

#[test]
fn terrarium_fixture_matches_triage_ranking_graph_and_machine_outputs() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.0.join(".seeds")).unwrap();
    fs::write(
        sandbox.0.join(".seeds/issues.jsonl"),
        include_str!("fixtures/terrarium-graph.jsonl"),
    )
    .unwrap();

    let triage = sandbox.seeds(&["--json", "triage"]);
    assert!(
        triage.status.success(),
        "{}",
        String::from_utf8_lossy(&triage.stderr)
    );
    let triage: serde_json::Value = serde_json::from_slice(&triage.stdout).unwrap();
    let issues = triage["data"].as_array().unwrap();
    assert_eq!(issues.len(), 3);
    assert_eq!(issues[0]["id"], "seed-b");
    assert_eq!(issues[0]["criticalPathLength"], 2);
    assert!(issues[0]["score"].as_f64().unwrap() > issues[1]["score"].as_f64().unwrap());

    let limited = sandbox.seeds(&["--json", "triage", "--limit", "2"]);
    let limited: serde_json::Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert_eq!(limited["data"].as_array().unwrap().len(), 2);

    let graph = sandbox.seeds(&["--json", "graph"]);
    assert!(
        graph.status.success(),
        "{}",
        String::from_utf8_lossy(&graph.stderr)
    );
    let graph: serde_json::Value = serde_json::from_slice(&graph.stdout).unwrap();
    assert_eq!(graph["data"]["nodes"].as_array().unwrap().len(), 6);
    assert_eq!(graph["data"]["edges"].as_array().unwrap().len(), 4);

    let open_graph = sandbox.seeds(&["--json", "graph", "--open-only"]);
    let open_graph: serde_json::Value = serde_json::from_slice(&open_graph.stdout).unwrap();
    assert_eq!(open_graph["data"]["nodes"].as_array().unwrap().len(), 5);
    assert_eq!(open_graph["data"]["edges"].as_array().unwrap().len(), 3);

    let robot_triage = sandbox.seeds(&["--robot", "triage"]);
    assert!(robot_triage.status.success());
    assert_eq!(
        String::from_utf8_lossy(&robot_triage.stdout)
            .lines()
            .count(),
        3
    );
    let robot_graph = sandbox.seeds(&["--robot", "graph"]);
    let robot_graph: serde_json::Value = serde_json::from_slice(&robot_graph.stdout).unwrap();
    assert_eq!(robot_graph["nodes"].as_array().unwrap().len(), 6);
    assert_eq!(robot_graph["edges"].as_array().unwrap().len(), 4);
}
