use rhizome::lock::{FileLock, LockMode};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{Duration, SystemTime},
};

struct Sandbox(PathBuf);

#[test]
fn plan_submit_preserves_explicit_child_order_and_reorder_contract() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let created = sandbox.seeds(&["--format", "json", "create", "--title", "Planning parent"]);
    let id: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let parent = id["data"]["id"].as_str().unwrap();
    let plan_path = sandbox.0.join("plan.json");
    fs::write(&plan_path, r#"{"template":"feature","sections":{"context":"This feature plan has enough context to pass the expected minimum text length validation.","approach":"Use a small implementation with clear ordering.","steps":[{"title":"First"},{"title":"Second","blocks":[1]}],"acceptance":["Both steps are represented"]}}"#).unwrap();
    let submit = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "submit",
        parent,
        "--plan",
        plan_path.to_str().unwrap(),
    ]);
    assert!(
        submit.status.success(),
        "{}",
        String::from_utf8_lossy(&submit.stderr)
    );
    let submitted: serde_json::Value = serde_json::from_slice(&submit.stdout).unwrap();
    let plan_id = submitted["data"]["id"].as_str().unwrap();
    let children = submitted["data"]["children"].as_array().unwrap();
    let first = children[0].as_str().unwrap();
    let second = children[1].as_str().unwrap();
    let first_issue = sandbox.seeds(&["--format", "json", "show", first]);
    let first_issue: serde_json::Value = serde_json::from_slice(&first_issue.stdout).unwrap();
    let second_issue = sandbox.seeds(&["--format", "json", "show", second]);
    let second_issue: serde_json::Value = serde_json::from_slice(&second_issue.stdout).unwrap();
    let parent_issue = sandbox.seeds(&["--format", "json", "show", parent]);
    let parent_issue: serde_json::Value = serde_json::from_slice(&parent_issue.stdout).unwrap();
    assert!(
        first_issue["data"]["blockedBy"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == second)
    );
    assert!(
        second_issue["data"]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == first)
    );
    assert!(
        second_issue["data"]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == parent)
    );
    assert_eq!(
        parent_issue["data"]["blockedBy"].as_array().unwrap().len(),
        2
    );
    assert!(
        sandbox
            .seeds(&["plan", "reorder", plan_id, second, first])
            .status
            .success()
    );
    let shown = sandbox.seeds(&["--format", "json", "plan", "show", plan_id]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(shown["data"]["plan"]["children"][0], second);
    assert!(
        !sandbox
            .seeds(&["plan", "reorder", plan_id, first])
            .status
            .success()
    );
    let issues_path = sandbox.0.join(".seeds/issues.jsonl");
    let plans_path = sandbox.0.join(".seeds/plans.jsonl");
    let issues_before = fs::read(&issues_path).unwrap();
    let plans_before = fs::read(&plans_path).unwrap();
    let issues_mtime = fs::metadata(&issues_path).unwrap().modified().unwrap();
    let plans_mtime = fs::metadata(&plans_path).unwrap().modified().unwrap();
    let index_path = sandbox.0.join(".seeds/index.db");
    let index_before = fs::metadata(&index_path).unwrap().modified().unwrap();
    for args in [
        vec!["plan", "show", plan_id],
        vec!["plan", "list"],
        vec!["plan", "templates"],
        vec!["plan", "prompt", parent],
        vec!["plan", "validate", plan_id],
    ] {
        let output = sandbox.seeds(&args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(fs::read(&issues_path).unwrap(), issues_before);
    assert_eq!(fs::read(&plans_path).unwrap(), plans_before);
    assert_eq!(
        fs::metadata(&issues_path).unwrap().modified().unwrap(),
        issues_mtime
    );
    assert_eq!(
        fs::metadata(&plans_path).unwrap().modified().unwrap(),
        plans_mtime
    );
    assert_eq!(
        fs::metadata(&index_path).unwrap().modified().unwrap(),
        index_before
    );
}

#[test]
fn plan_prompt_infers_domain_and_fills_bounded_prior_art_without_mutation() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let mulch = sandbox.0.join(".mulch");
    fs::create_dir_all(mulch.join("expertise")).unwrap();
    fs::write(
        mulch.join("mulch.config.yaml"),
        "version: '1'\ndomains:\n  seeds: {}\n  docs: {}\n",
    )
    .unwrap();
    fs::write(
        mulch.join("expertise/seeds.jsonl"),
        (0..7)
            .map(|n| serde_json::json!({"id":format!("mx-{n}"),"type":"pattern","name":format!("Pattern {n}"),"description":"A useful fixture."}).to_string())
            .chain(std::iter::once(serde_json::json!({"id":"mx-risk","type":"failure","content":"Avoid this failure."}).to_string()))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let created = sandbox.seeds(&[
        "--format",
        "json",
        "create",
        "--title",
        "Planning",
        "--labels",
        "seeds",
        "--description",
        "Touch src/seeds/plan.rs",
    ]);
    let created: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created["data"]["id"].as_str().unwrap();
    let issue_path = sandbox.0.join(".seeds/issues.jsonl");
    let plans_path = sandbox.0.join(".seeds/plans.jsonl");
    let issue_bytes = fs::read(&issue_path).unwrap();
    let plan_bytes = fs::read(&plans_path).ok();
    let prompt = sandbox.seeds(&["--format", "json", "plan", "prompt", id]);
    assert!(prompt.status.success());
    let prompt: serde_json::Value = serde_json::from_slice(&prompt.stdout).unwrap();
    let request = &prompt["data"]["plan_request"];
    assert_eq!(request["domain"], "seeds");
    let sections = request["sections"].as_array().unwrap();
    let approach = sections.iter().find(|s| s["name"] == "approach").unwrap();
    assert_eq!(approach["prior_art"].as_array().unwrap().len(), 5);
    assert_eq!(approach["prior_art"][0]["id"], "mx-0");
    let risks = sections.iter().find(|s| s["name"] == "risks").unwrap();
    assert_eq!(risks["prior_art"][0]["id"], "mx-risk");
    let context = sections.iter().find(|s| s["name"] == "context").unwrap();
    assert_eq!(context["prior_art"].as_array().unwrap().len(), 0);
    let explicit = sandbox.seeds(&["--format", "json", "plan", "prompt", id, "--domain", "docs"]);
    let explicit: serde_json::Value = serde_json::from_slice(&explicit.stdout).unwrap();
    assert_eq!(explicit["data"]["plan_request"]["domain"], "docs");
    assert!(
        explicit["data"]["plan_request"]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|section| section["prior_art"].as_array().unwrap().is_empty())
    );
    assert_eq!(fs::read(&issue_path).unwrap(), issue_bytes);
    assert_eq!(fs::read(&plans_path).ok(), plan_bytes);
    let path_issue = sandbox.seeds(&[
        "--format",
        "json",
        "create",
        "--title",
        "Path inference",
        "--description",
        "Implementation touches src/seeds/plan.rs",
    ]);
    let path_issue: serde_json::Value = serde_json::from_slice(&path_issue.stdout).unwrap();
    let path_id = path_issue["data"]["id"].as_str().unwrap();
    let inferred = sandbox.seeds(&["--format", "json", "plan", "prompt", path_id]);
    let inferred: serde_json::Value = serde_json::from_slice(&inferred.stdout).unwrap();
    assert_eq!(inferred["data"]["plan_request"]["domain"], "seeds");
}

#[test]
fn plan_prompt_and_decision_keep_standalone_behavior_without_mulch_context() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let created = sandbox.seeds(&["--format", "json", "create", "--title", "No domain"]);
    let created: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created["data"]["id"].as_str().unwrap();
    let prompt = sandbox.seeds(&["--format", "json", "plan", "prompt", id]);
    let prompt: serde_json::Value = serde_json::from_slice(&prompt.stdout).unwrap();
    assert!(prompt["data"]["plan_request"]["domain"].is_null());
    assert!(
        prompt["data"]["plan_request"]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|section| section["prior_art"].as_array().unwrap().is_empty())
    );
}

#[test]
fn plan_prompt_rejects_invalid_domain_names_before_decision_writes() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let created = sandbox.seeds(&["--format", "json", "create", "--title", "Invalid domain"]);
    let created: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created["data"]["id"].as_str().unwrap();
    let prompt = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "prompt",
        id,
        "--domain",
        "../outside",
    ]);
    assert!(!prompt.status.success());
    assert!(
        format!(
            "{}{}",
            String::from_utf8_lossy(&prompt.stdout),
            String::from_utf8_lossy(&prompt.stderr)
        )
        .contains("invalid domain: ../outside")
    );

    let plan_path = sandbox.0.join("plan.json");
    fs::write(&plan_path, r#"{"template":"feature","sections":{"context":"Enough context for a fixture plan that passes the minimum length requirement.","approach":"Should never persist.","steps":[{"title":"First"},{"title":"Second"}],"acceptance":["Saved"]}}"#).unwrap();
    let issues_path = sandbox.0.join(".seeds/issues.jsonl");
    let issues_before = fs::read(&issues_path).unwrap();
    let result = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "submit",
        id,
        "--plan",
        plan_path.to_str().unwrap(),
        "--record-decision",
        "--domain",
        "../outside",
    ]);
    assert!(!result.status.success());
    assert!(
        format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        )
        .contains("invalid domain: ../outside")
    );
    assert_eq!(fs::read(issues_path).unwrap(), issues_before);
    assert!(!sandbox.0.join(".seeds/plans.jsonl").exists());
}

#[test]
#[cfg(unix)]
fn plan_prior_art_rejects_expertise_symlink_escape() {
    let sandbox = Sandbox::new();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&sandbox.0)
            .status()
            .unwrap()
            .success()
    );
    assert!(sandbox.seeds(&["init"]).status.success());
    let mulch = sandbox.0.join(".mulch");
    fs::create_dir_all(mulch.join("expertise")).unwrap();
    fs::write(
        mulch.join("mulch.config.yaml"),
        "version: '1'\ndomains:\n  seeds: {}\n",
    )
    .unwrap();
    let outside = sandbox.0.with_extension("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(
        outside.join("seeds.jsonl"),
        r#"{"id":"mx-secret","type":"pattern","content":"Unrelated external fixture secret."}"#,
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        outside.join("seeds.jsonl"),
        mulch.join("expertise/seeds.jsonl"),
    )
    .unwrap();
    let created = sandbox.seeds(&[
        "--format",
        "json",
        "create",
        "--title",
        "Contained",
        "--labels",
        "seeds",
    ]);
    let created: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created["data"]["id"].as_str().unwrap();
    let prompt = sandbox.seeds(&["--format", "json", "plan", "prompt", id]);
    let prompt: serde_json::Value = serde_json::from_slice(&prompt.stdout).unwrap();
    assert!(
        prompt["data"]["plan_request"]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|section| section["prior_art"].as_array().unwrap().is_empty())
    );
    assert!(
        !prompt
            .to_string()
            .contains("Unrelated external fixture secret")
    );

    fs::remove_dir_all(&mulch).unwrap();
    fs::write(
        outside.join("mulch.config.yaml"),
        "version: '1'\ndomains:\n  seeds: {}\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, &mulch).unwrap();
    let prompt = sandbox.seeds(&["--format", "json", "plan", "prompt", id]);
    let prompt: serde_json::Value = serde_json::from_slice(&prompt.stdout).unwrap();
    assert!(prompt["data"]["plan_request"]["domain"].is_null());
    assert!(
        !prompt
            .to_string()
            .contains("Unrelated external fixture secret")
    );
    fs::remove_dir_all(outside).unwrap();
}

#[test]
fn record_decision_uses_native_mulch_flags_after_plan_persistence() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    fs::create_dir_all(sandbox.0.join(".mulch")).unwrap();
    fs::write(
        sandbox.0.join(".mulch/mulch.config.yaml"),
        "version: '1'\ndomains:\n  seeds: {}\n",
    )
    .unwrap();
    let bin = sandbox.0.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let args_file = sandbox.0.join("mulch-args");
    let stub = bin.join("mulch");
    fs::write(&stub, format!("#!/bin/sh\n\"$SEEDS_BIN\" create --title 'Lock probe' >/dev/null 2>&1 || exit 31\nprintf '%s\\n' \"$@\" > '{}'\n", args_file.display())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let created = sandbox.seeds(&[
        "--format", "json", "create", "--title", "Decision", "--labels", "seeds",
    ]);
    let created: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created["data"]["id"].as_str().unwrap();
    let path = sandbox.0.join("plan.json");
    fs::write(&path, r#"{"template":"feature","sections":{"context":"Enough context for a fixture plan that passes the minimum length requirement.","approach":"Use a native mulch call after saving the plan.","steps":[{"title":"First"},{"title":"Second"}],"acceptance":["Saved"]}}"#).unwrap();
    let path_arg = path.to_str().unwrap();
    let seeds_bin = env!("CARGO_BIN_EXE_seeds");
    let output = Command::new(env!("CARGO_BIN_EXE_seeds"))
        .args([
            "--format",
            "json",
            "plan",
            "submit",
            id,
            "--plan",
            path_arg,
            "--record-decision",
        ])
        .current_dir(&sandbox.0)
        .env(
            "PATH",
            format!(
                "{}:{}",
                bin.display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .env("SEEDS_BIN", seeds_bin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let args = fs::read_to_string(args_file).unwrap();
    assert!(args.starts_with("record\nseeds\n--type\ndecision\n"));
    assert!(args.contains("--evidence-seeds\npl-"));
    assert!(args.contains("--format\njson\n"));
    assert!(!args.contains("--json"));
    let persisted = fs::read_to_string(sandbox.0.join(".seeds/plans.jsonl")).unwrap();
    assert!(persisted.contains("native mulch call"));
}

#[test]
fn plan_journal_recovers_both_jsonl_files_before_next_mutation() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let created = sandbox.seeds(&["--format", "json", "create", "--title", "Parent"]);
    let value: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let parent = value["data"]["id"].as_str().unwrap();
    let made = sandbox.seeds(&["--format", "json", "plan", "create", parent]);
    assert!(made.status.success());
    let plan: serde_json::Value = serde_json::from_slice(&made.stdout).unwrap();
    let issues_path = sandbox.0.join(".seeds/issues.jsonl");
    let plans_path = sandbox.0.join(".seeds/plans.jsonl");
    let issues: Vec<serde_json::Value> = String::from_utf8(fs::read(&issues_path).unwrap())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut plans: Vec<serde_json::Value> = String::from_utf8(fs::read(&plans_path).unwrap())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    plans[0]["legacyPlanField"] = serde_json::json!({"preserve":true});
    fs::write(
        sandbox.0.join(".seeds/plan-transaction.json"),
        serde_json::to_vec(&serde_json::json!({"issues":issues,"plans":plans})).unwrap(),
    )
    .unwrap();
    fs::write(&issues_path, b"").unwrap();
    fs::write(&plans_path, b"").unwrap();
    assert!(
        !sandbox
            .seeds(&["plan", "show", plan["data"]["id"].as_str().unwrap()])
            .status
            .success()
    );
    assert_eq!(fs::read(&issues_path).unwrap(), b"");
    assert_eq!(fs::read(&plans_path).unwrap(), b"");
    let review = sandbox.seeds(&[
        "plan",
        "review",
        plan["data"]["id"].as_str().unwrap(),
        "--by",
        "reviewer",
    ]);
    assert!(
        review.status.success(),
        "{}",
        String::from_utf8_lossy(&review.stderr)
    );
    assert!(!sandbox.0.join(".seeds/plan-transaction.json").exists());
    assert!(String::from_utf8_lossy(&fs::read(&issues_path).unwrap()).contains(parent));
    assert!(String::from_utf8_lossy(&fs::read(&plans_path).unwrap()).contains("reviewer"));
    assert!(String::from_utf8_lossy(&fs::read(&plans_path).unwrap()).contains("legacyPlanField"));
}

#[test]
fn plan_adopt_edit_outcome_review_and_release_keep_links_consistent() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let parent_out = sandbox.seeds(&["--format", "json", "create", "--title", "Parent"]);
    let parent_json: serde_json::Value = serde_json::from_slice(&parent_out.stdout).unwrap();
    let parent = parent_json["data"]["id"].as_str().unwrap();
    let extra_out = sandbox.seeds(&[
        "--format",
        "json",
        "create",
        "--title",
        "Existing child",
        "--description",
        "<!-- seeds:plan-backref:start -->\nRun `sd plan show legacy-id` for the full plan.\n<!-- seeds:plan-backref:end -->\n\nmanual note",
    ]);
    let extra_json: serde_json::Value = serde_json::from_slice(&extra_out.stdout).unwrap();
    let extra = extra_json["data"]["id"].as_str().unwrap();
    let file = sandbox.0.join("plan.json");
    fs::write(&file,r#"{"template":"feature","sections":{"context":"This feature plan has enough context to pass the expected minimum text length validation.","approach":"Initial approach text","steps":[{"title":"One"},{"title":"Two"}],"acceptance":["Works"]}}"#).unwrap();
    let submitted = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "submit",
        parent,
        "--plan",
        file.to_str().unwrap(),
    ]);
    assert!(
        submitted.status.success(),
        "{}",
        String::from_utf8_lossy(&submitted.stderr)
    );
    let submitted: serde_json::Value = serde_json::from_slice(&submitted.stdout).unwrap();
    let plan_id = submitted["data"]["id"].as_str().unwrap();
    let second = submitted["data"]["children"][1].as_str().unwrap();
    let adopt = sandbox.seeds(&["plan", "adopt", plan_id, extra, "--before", second]);
    assert!(
        adopt.status.success(),
        "{}",
        String::from_utf8_lossy(&adopt.stderr)
    );
    let issue = sandbox.seeds(&["--format", "json", "show", extra]);
    let issue: serde_json::Value = serde_json::from_slice(&issue.stdout).unwrap();
    assert_eq!(issue["data"]["plan_id"], plan_id);
    assert!(
        issue["data"]["description"]
            .as_str()
            .unwrap()
            .contains("seeds:plan-backref:start")
    );
    assert!(
        issue["data"]["description"]
            .as_str()
            .unwrap()
            .contains(&format!("Run `seeds plan show {plan_id}` for the full plan."))
    );
    assert!(
        !issue["data"]["description"]
            .as_str()
            .unwrap()
            .contains("Run `sd plan show legacy-id` for the full plan.")
    );
    assert!(
        sandbox
            .seeds(&[
                "plan",
                "edit",
                plan_id,
                "--name",
                "Renamed",
                "--section",
                "approach",
                "Updated approach"
            ])
            .status
            .success()
    );
    assert!(
        sandbox
            .seeds(&[
                "plan",
                "outcome",
                plan_id,
                "--result",
                "partial",
                "--note",
                "Some work remains"
            ])
            .status
            .success()
    );
    assert!(
        sandbox
            .seeds(&["plan", "review", parent, "--by", "reviewer"])
            .status
            .success()
    );
    let release = sandbox.seeds(&["plan", "release", plan_id, extra]);
    assert!(
        release.status.success(),
        "{}",
        String::from_utf8_lossy(&release.stderr)
    );
    let issue = sandbox.seeds(&["--format", "json", "show", extra]);
    let issue: serde_json::Value = serde_json::from_slice(&issue.stdout).unwrap();
    assert!(issue["data"].get("plan_id").is_none());
    assert_eq!(issue["data"]["status"], "open");
    let plan = sandbox.seeds(&["--format", "json", "plan", "show", plan_id]);
    let plan: serde_json::Value = serde_json::from_slice(&plan.stdout).unwrap();
    assert_eq!(plan["data"]["plan"]["name"], "Renamed");
    assert_eq!(plan["data"]["plan"]["outcome"], "partial");
    assert_eq!(plan["data"]["plan"]["reviewedBy"], "reviewer");
    assert_eq!(
        plan["data"]["plan"]["children"].as_array().unwrap().len(),
        2
    );
}

#[test]
fn malformed_duplicate_plan_input_does_not_change_either_store() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let parent = sandbox.seeds(&["--format", "json", "create", "--title", "Parent"]);
    let parent: serde_json::Value = serde_json::from_slice(&parent.stdout).unwrap();
    let child = sandbox.seeds(&[
        "--format", "json", "create", "--title", "Existing", "--labels", "manual",
    ]);
    let child: serde_json::Value = serde_json::from_slice(&child.stdout).unwrap();
    let p = parent["data"]["id"].as_str().unwrap();
    let c = child["data"]["id"].as_str().unwrap();
    let path = sandbox.0.join("bad.json");
    fs::write(&path,format!(r#"{{"template":"feature","sections":{{"context":"This feature plan has enough context to pass the expected minimum text length validation.","approach":"Approach","steps":[{{"existing_seed":"{c}"}},{{"existing_seed":"{c}"}}],"acceptance":["Works"]}}}}"#)).unwrap();
    let issues = sandbox.0.join(".seeds/issues.jsonl");
    let plans = sandbox.0.join(".seeds/plans.jsonl");
    let old_issues = fs::read(&issues).unwrap();
    let plans_existed = plans.exists();
    let old_plans = fs::read(&plans).unwrap_or_default();
    assert!(
        !sandbox
            .seeds(&["plan", "submit", p, "--plan", path.to_str().unwrap()])
            .status
            .success()
    );
    assert_eq!(fs::read(&issues).unwrap(), old_issues);
    assert_eq!(plans.exists(), plans_existed);
    assert_eq!(fs::read(&plans).unwrap_or_default(), old_plans);
    fs::write(&path,format!(r#"{{"template":"feature","sections":{{"context":"This feature plan has enough context to pass the expected minimum text length validation.","approach":"Adopt existing work without replacing its issue fields.","steps":[{{"existing_seed":"{c}","labels":["Extra"]}},{{"title":"Fresh child"}}],"acceptance":["Works"]}}}}"#)).unwrap();
    let adopted = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "submit",
        p,
        "--plan",
        path.to_str().unwrap(),
    ]);
    assert!(
        adopted.status.success(),
        "{}",
        String::from_utf8_lossy(&adopted.stderr)
    );
    let adopted: serde_json::Value = serde_json::from_slice(&adopted.stdout).unwrap();
    assert_eq!(adopted["data"]["adoptedChildren"][0], c);
    let issue = sandbox.seeds(&["--format", "json", "show", c]);
    let issue: serde_json::Value = serde_json::from_slice(&issue.stdout).unwrap();
    assert_eq!(issue["data"]["title"], "Existing");
    assert!(
        issue["data"]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|label| label == "manual")
    );
    assert!(
        issue["data"]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|label| label == "extra")
    );
}

#[test]
fn plan_overwrite_reuses_matching_children_and_preserves_revision_history() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let parent = sandbox.seeds(&["--format", "json", "create", "--title", "Parent"]);
    let parent: serde_json::Value = serde_json::from_slice(&parent.stdout).unwrap();
    let pid = parent["data"]["id"].as_str().unwrap();
    let file = sandbox.0.join("plan.json");
    let body = |second: &str| {
        format!(
            r#"{{"template":"feature","name":"History","sections":{{"context":"This feature plan has enough context to pass the expected minimum text length validation.","approach":"Keep the work clear.","steps":[{{"title":"Stable child"}},{{"title":"{second}"}}],"acceptance":["Works"]}}}}"#
        )
    };
    fs::write(&file, body("Old child")).unwrap();
    let first = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "submit",
        pid,
        "--plan",
        file.to_str().unwrap(),
    ]);
    let first: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    let first_id = first["data"]["children"][0].as_str().unwrap();
    let old_id = first["data"]["children"][1].as_str().unwrap();
    let created_at = first["data"]["createdAt"].clone();
    assert!(
        sandbox
            .seeds(&["update", first_id, "--status", "in-progress"])
            .status
            .success()
    );
    fs::write(&file, body("New child")).unwrap();
    let overwrite = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "submit",
        pid,
        "--plan",
        file.to_str().unwrap(),
        "--overwrite",
    ]);
    assert!(
        overwrite.status.success(),
        "{}",
        String::from_utf8_lossy(&overwrite.stderr)
    );
    let next: serde_json::Value = serde_json::from_slice(&overwrite.stdout).unwrap();
    assert_eq!(next["data"]["revision"], 2);
    assert_eq!(next["data"]["createdAt"], created_at);
    assert_eq!(next["data"]["children"][0], first_id);
    assert_ne!(next["data"]["children"][1], old_id);
    let old = sandbox.seeds(&["--format", "json", "show", old_id]);
    let old: serde_json::Value = serde_json::from_slice(&old.stdout).unwrap();
    assert_eq!(old["data"]["status"], "open");
    assert!(old["data"].get("planStepIndex").is_none());
    let preserved = sandbox.seeds(&["--format", "json", "show", first_id]);
    let preserved: serde_json::Value = serde_json::from_slice(&preserved.stdout).unwrap();
    assert_eq!(preserved["data"]["status"], "in_progress");
}

#[test]
fn nested_plan_template_hides_child_until_subplan_is_created() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let parent = sandbox.seeds(&["--format", "json", "create", "--title", "Parent"]);
    let parent: serde_json::Value = serde_json::from_slice(&parent.stdout).unwrap();
    let pid = parent["data"]["id"].as_str().unwrap();
    let path = sandbox.0.join("plan.json");
    fs::write(&path,r#"{"template":"feature","sections":{"context":"This feature plan has enough context to pass the expected minimum text length validation.","approach":"Nest the specialized plan.","steps":[{"title":"Nested child","plan_template":"refactor"},{"title":"Normal child"}],"acceptance":["Works"]}}"#).unwrap();
    let submitted = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "submit",
        pid,
        "--plan",
        path.to_str().unwrap(),
    ]);
    assert!(
        submitted.status.success(),
        "{} {}",
        String::from_utf8_lossy(&submitted.stderr),
        String::from_utf8_lossy(&submitted.stdout)
    );
    let submitted: serde_json::Value = serde_json::from_slice(&submitted.stdout).unwrap();
    let child = submitted["data"]["children"][0].as_str().unwrap();
    let ready = sandbox.seeds(&["--format", "json", "ready"]);
    let ready: serde_json::Value = serde_json::from_slice(&ready.stdout).unwrap();
    assert!(
        !ready["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == child)
    );
    let prompt = sandbox.seeds(&["--format", "json", "plan", "prompt", child]);
    let prompt: serde_json::Value = serde_json::from_slice(&prompt.stdout).unwrap();
    assert_eq!(prompt["data"]["plan_request"]["template"], "refactor");
    let nested = sandbox.seeds(&["--format", "json", "plan", "create", child]);
    assert!(
        nested.status.success(),
        "{}",
        String::from_utf8_lossy(&nested.stderr)
    );
    let ready = sandbox.seeds(&["--format", "json", "ready"]);
    let ready: serde_json::Value = serde_json::from_slice(&ready.stdout).unwrap();
    assert!(
        ready["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == child)
    );
}

#[test]
fn custom_template_nested_fields_validate_before_plan_writes() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let parent = sandbox.seeds(&["--format", "json", "create", "--title", "Parent"]);
    let parent: serde_json::Value = serde_json::from_slice(&parent.stdout).unwrap();
    let pid = parent["data"]["id"].as_str().unwrap();
    fs::write(sandbox.0.join(".seeds/config.yaml"),"project: seeds\nversion: '1'\nplan_templates:\n  custom:\n    name: custom\n    sections:\n      context: { required: true, kind: text }\n      metadata:\n        required: true\n        kind:\n          owner: { required: true, kind: text }\n      steps: { required: true, kind: steps, min: 1 }\n      acceptance: { required: true, kind: list, min: 1, item: text }\n").unwrap();
    let file = sandbox.0.join("custom.json");
    fs::write(&file,r#"{"template":"custom","sections":{"context":"Context","metadata":{},"steps":[{"title":"One"}],"acceptance":["Works"]}}"#).unwrap();
    let issue_path = sandbox.0.join(".seeds/issues.jsonl");
    let before = fs::read(&issue_path).unwrap();
    assert!(
        !sandbox
            .seeds(&["plan", "submit", pid, "--plan", file.to_str().unwrap()])
            .status
            .success()
    );
    assert_eq!(fs::read(&issue_path).unwrap(), before);
    assert!(!sandbox.0.join(".seeds/plans.jsonl").exists());
    fs::write(&file,r#"{"template":"custom","sections":{"context":"Context","metadata":{"owner":"Rona"},"steps":[{"title":"One"}],"acceptance":["Works"]}}"#).unwrap();
    let submitted = sandbox.seeds(&[
        "--format",
        "json",
        "plan",
        "submit",
        pid,
        "--plan",
        file.to_str().unwrap(),
    ]);
    assert!(
        submitted.status.success(),
        "{}",
        String::from_utf8_lossy(&submitted.stderr)
    );
}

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
            .seeds(&["--format", "json", "create", "--title", "toon issue"])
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

    for shell in ["bash", "zsh", "fish", "nushell", "power-shell"] {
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

    let output = sandbox.seeds(&["--format", "json", "doctor"]);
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

    let created = sandbox.seeds(&["--format", "json", "create", "--title", "recovered issue"]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let listed = sandbox.seeds(&["--format", "json", "list"]);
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
        "--format", "json",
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
    let indexed = sandbox.seeds(&["--format", "json", "show", "seeds-0tk"]);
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

    let triage = sandbox.seeds(&["--format", "json", "triage"]);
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

    let limited = sandbox.seeds(&["--format", "json", "triage", "--limit", "2"]);
    let limited: serde_json::Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert_eq!(limited["data"].as_array().unwrap().len(), 2);

    let graph = sandbox.seeds(&["--format", "json", "graph"]);
    assert!(
        graph.status.success(),
        "{}",
        String::from_utf8_lossy(&graph.stderr)
    );
    let graph: serde_json::Value = serde_json::from_slice(&graph.stdout).unwrap();
    assert_eq!(graph["data"]["nodes"].as_array().unwrap().len(), 6);
    assert_eq!(graph["data"]["edges"].as_array().unwrap().len(), 4);

    let open_graph = sandbox.seeds(&["--format", "json", "graph", "--open-only"]);
    let open_graph: serde_json::Value = serde_json::from_slice(&open_graph.stdout).unwrap();
    assert_eq!(open_graph["data"]["nodes"].as_array().unwrap().len(), 5);
    assert_eq!(open_graph["data"]["edges"].as_array().unwrap().len(), 3);

    let robot_triage = sandbox.seeds(&["--robot", "triage"]);
    assert!(robot_triage.status.success());
    let robot_triage: serde_json::Value = serde_json::from_slice(&robot_triage.stdout).unwrap();
    assert_eq!(robot_triage["data"].as_array().unwrap().len(), 3);
    let robot_graph = sandbox.seeds(&["--robot", "graph"]);
    let robot_graph: serde_json::Value = serde_json::from_slice(&robot_graph.stdout).unwrap();
    assert_eq!(robot_graph["data"]["nodes"].as_array().unwrap().len(), 6);
    assert_eq!(robot_graph["data"]["edges"].as_array().unwrap().len(), 4);
}

#[test]
fn external_changes_deduplication_readiness_and_dot() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let path = sandbox.0.join(".seeds/issues.jsonl");
    let row = |id: &str, title: &str, status: &str| {
        format!(
            r#"{{"id":"{id}","title":"{title}","status":"{status}","priority":2,"createdAt":"2026-01-01T00:00:00Z","updatedAt":"2026-01-01T00:00:00Z"}}"#
        )
    };
    fs::write(
        &path,
        format!(
            "{}\n{}\n{}\n{}\n",
            row("a", "old", "open"),
            row("b", "closed", "closed"),
            row("a", "new", "open"),
            row("c", "active", "in_progress")
        ),
    )
    .unwrap();
    let output = sandbox.seeds(&["--format", "json", "list", "--ready"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["data"].as_array().unwrap().len(), 1);
    assert_eq!(data["data"][0]["title"], "new");
    let dot = sandbox.seeds(&["graph", "--dot"]);
    assert!(String::from_utf8_lossy(&dot.stdout).starts_with("digraph G"));
    assert!(
        sandbox
            .seeds(&["update", "a", "--title", "changed"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(path).unwrap().lines().count(), 3);
}

#[test]
fn new_commands_and_output_flags() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    assert!(sandbox.0.join(".seeds/config.yaml").exists());
    assert!(
        fs::read_to_string(sandbox.0.join(".seeds/.gitignore"))
            .unwrap()
            .contains("index.db*")
    );
    let created = sandbox.seeds(&[
        "--format", "json",
        "create",
        "--title",
        "example",
        "--type",
        "bug",
        "--priority",
        "P1",
        "--labels",
        "rust,cli",
    ]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = data["data"]["id"].as_str().unwrap();
    assert_eq!(id.rsplit('-').next().unwrap().len(), 6);
    assert_eq!(data["data"]["labels"].as_array().unwrap().len(), 2);
    assert!(
        sandbox
            .seeds(&[
                "update",
                id,
                "--status",
                "in_progress",
                "--description",
                "hello",
                "--add-label",
                "new"
            ])
            .status
            .success()
    );
    for args in [
        vec!["ready"],
        vec!["blocked"],
        vec!["search", "example"],
        vec!["stats"],
        vec!["priority"],
        vec!["insights"],
        vec!["slack"],
        vec!["find-cycles"],
        vec!["doctor", "--fix"],
        vec!["dep", "list", id],
        vec!["label", "list", id],
    ] {
        assert!(sandbox.seeds(&args).status.success(), "{args:?}");
    }
    let failed = sandbox.seeds(&["--robot", "show", "missing"]);
    let data: serde_json::Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(data["ok"], false);
    assert!(
        sandbox
            .seeds(&["close", id, "--reason", "done"])
            .status
            .success()
    );
    let list = sandbox.seeds(&["--format", "json", "list"]);
    let data: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
    assert!(data["data"].as_array().unwrap().is_empty());
    assert!(sandbox.seeds(&["--version"]).status.success());
    let global = sandbox.seeds(&["list", "--robot", "--format", "json", "--all"]);
    let data: serde_json::Value = serde_json::from_slice(&global.stdout).unwrap();
    assert_eq!(data["ok"], true);
    assert_eq!(data["data"].as_array().unwrap().len(), 1);
    assert!(sandbox.seeds(&["--quiet", "stats"]).stdout.is_empty());
    let filtered = sandbox.seeds(&[
        "--format", "json",
        "list",
        "--all",
        "--type",
        "bug",
        "--priority",
        "P1",
        "--sort",
        "priority",
        "--limit",
        "1",
    ]);
    let filtered: serde_json::Value = serde_json::from_slice(&filtered.stdout).unwrap();
    assert_eq!(filtered["data"].as_array().unwrap().len(), 1);
    let shown = sandbox.seeds(&["--format", "json", "show", id]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(shown["data"]["closeReason"], "done");
}

#[test]
fn claims_are_exclusive_and_force_can_override_them() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let created = sandbox.seeds(&["--format", "json", "create", "--title", "claimable"]);
    assert!(created.status.success());
    let data: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = data["data"]["id"].as_str().unwrap();

    let spawn = |agent: &str| {
        Command::new(env!("CARGO_BIN_EXE_seeds"))
            .args(["update", id, "--claim", "--as", agent])
            .current_dir(&sandbox.0)
            .spawn()
            .unwrap()
    };
    let mut alice = spawn("alice");
    let mut bob = spawn("bob");
    let mut codes = [
        alice.wait().unwrap().code().unwrap(),
        bob.wait().unwrap().code().unwrap(),
    ];
    codes.sort();
    assert_eq!(codes, [0, rhizome::output::ExitCode::Conflict as i32]);

    let shown = sandbox.seeds(&["--format", "json", "show", id]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    let owner = shown["data"]["assignee"].as_str().unwrap();
    assert!(
        sandbox
            .seeds(&["update", id, "--claim", "--as", owner])
            .status
            .success()
    );
    let other = if owner == "alice" { "bob" } else { "alice" };
    assert_eq!(
        sandbox
            .seeds(&["update", id, "--claim", "--as", other])
            .status
            .code(),
        Some(rhizome::output::ExitCode::Conflict as i32)
    );
    assert!(
        sandbox
            .seeds(&["update", id, "--claim", "--as", other, "--force"])
            .status
            .success()
    );
    assert!(sandbox.seeds(&["close", id]).status.success());
    assert_eq!(
        sandbox
            .seeds(&["update", id, "--claim", "--as", other])
            .status
            .code(),
        Some(rhizome::output::ExitCode::Conflict as i32)
    );
    assert!(
        sandbox
            .seeds(&["update", id, "--claim", "--as", other, "--force"])
            .status
            .success()
    );
}

#[test]
fn batch2_features_work_end_to_end() {
    let sandbox = Sandbox::new();
    let dir = sandbox.0.as_path();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test User"]);

    assert!(sandbox.seeds(&["init"]).status.success());

    let c1 = sandbox.seeds(&[
        "--format", "json", "create", "--title", "root", "--label", "backend",
    ]);
    assert!(c1.status.success());
    let id1 = serde_json::from_slice::<serde_json::Value>(&c1.stdout).unwrap()["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let c2 = sandbox.seeds(&[
        "--format", "json", "create", "--title", "followup", "--from", &id1, "--label", "frontend",
    ]);
    assert!(c2.status.success());
    let c2_json: serde_json::Value = serde_json::from_slice(&c2.stdout).unwrap();
    let id2 = c2_json["data"]["id"].as_str().unwrap().to_string();
    assert_eq!(c2_json["data"]["discoveredFrom"], id1);
    assert!(c2_json["data"]["blockedBy"].is_null());

    let c3 = sandbox.seeds(&["--format", "json", "create", "--title", "unlabeled task"]);
    assert!(c3.status.success());
    let id3 = serde_json::from_slice::<serde_json::Value>(&c3.stdout).unwrap()["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // list --unlabeled and --label-any
    let unlabeled = sandbox.seeds(&["--format", "json", "list", "--unlabeled"]);
    let unlabeled_json: serde_json::Value = serde_json::from_slice(&unlabeled.stdout).unwrap();
    assert_eq!(unlabeled_json["data"].as_array().unwrap().len(), 1);
    assert_eq!(unlabeled_json["data"][0]["id"], id3);

    let any_lbl = sandbox.seeds(&["--format", "json", "list", "--label-any", "backend,frontend"]);
    let any_lbl_json: serde_json::Value = serde_json::from_slice(&any_lbl.stdout).unwrap();
    assert_eq!(any_lbl_json["data"].as_array().unwrap().len(), 2);

    // ready --label-any
    let ready_lbl = sandbox.seeds(&["--format", "json", "ready", "--label-any", "frontend"]);
    let ready_lbl_json: serde_json::Value = serde_json::from_slice(&ready_lbl.stdout).unwrap();
    assert_eq!(ready_lbl_json["data"].as_array().unwrap().len(), 1);
    assert_eq!(ready_lbl_json["data"][0]["id"], id2);

    // sync commits .seeds, then second sync is a no-op
    let sync1 = sandbox.seeds(&["--format", "json", "sync"]);
    assert!(sync1.status.success());
    let sync1_json: serde_json::Value = serde_json::from_slice(&sync1.stdout).unwrap();
    assert_eq!(sync1_json["data"]["committed"], true);

    let sync2 = sandbox.seeds(&["--format", "json", "sync"]);
    assert!(sync2.status.success());
    let sync2_json: serde_json::Value = serde_json::from_slice(&sync2.stdout).unwrap();
    assert_eq!(sync2_json["data"]["committed"], false);

    // block / unblock
    assert!(sandbox.seeds(&["block", &id2, "--by", &id1]).status.success());
    assert!(sandbox.seeds(&["block", &id2, "--by", &id3]).status.success());
    let unblock_ambiguous = sandbox.seeds(&["unblock", &id2]);
    assert!(!unblock_ambiguous.status.success());
    assert!(sandbox.seeds(&["unblock", &id2, "--by", &id1]).status.success());
    assert!(sandbox.seeds(&["unblock", &id2]).status.success());

    // block again for kanban/tracks/diff
    assert!(sandbox.seeds(&["block", &id2, "--by", &id1]).status.success());

    // prime (Table, Json, Toon)
    assert!(sandbox.seeds(&["prime"]).status.success());
    assert!(sandbox.seeds(&["--format", "toon", "prime"]).status.success());
    let prime = sandbox.seeds(&["--format", "json", "prime"]);
    let prime_json: serde_json::Value = serde_json::from_slice(&prime.stdout).unwrap();
    assert_eq!(prime_json["data"]["summary"]["open"], 3);
    assert_eq!(prime_json["data"]["summary"]["ready"], 2);
    assert_eq!(prime_json["data"]["summary"]["blocked"], 1);

    // tracks
    let tracks = sandbox.seeds(&["--format", "json", "tracks"]);
    assert!(tracks.status.success());
    let tracks_json: serde_json::Value = serde_json::from_slice(&tracks.stdout).unwrap();
    assert_eq!(tracks_json["data"]["totalTracks"], 2);

    // kanban
    let kanban = sandbox.seeds(&["--format", "json", "kanban"]);
    assert!(kanban.status.success());
    let kanban_json: serde_json::Value = serde_json::from_slice(&kanban.stdout).unwrap();
    assert_eq!(kanban_json["data"]["open"].as_array().unwrap().len(), 2);
    assert_eq!(kanban_json["data"]["blocked"].as_array().unwrap().len(), 1);

    // diff against HEAD
    let diff = sandbox.seeds(&["--format", "json", "diff"]);
    assert!(diff.status.success());
    let diff_json: serde_json::Value = serde_json::from_slice(&diff.stdout).unwrap();
    assert!(!diff_json["data"]["changed"].as_array().unwrap().is_empty());
}

#[test]
fn sync_refuses_unrelated_staged_files() {
    let sandbox = Sandbox::new();
    for args in [
        &["init"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
    ] {
        assert!(std::process::Command::new("git")
            .args(args)
            .current_dir(&sandbox.0)
            .status()
            .unwrap()
            .success());
    }
    assert!(sandbox.seeds(&["init"]).status.success());
    assert!(sandbox.seeds(&["sync"]).status.success());

    // Create and stage an unrelated file, plus modify .seeds via create
    std::fs::write(sandbox.0.join("unrelated.txt"), "hello\n").unwrap();
    let add = std::process::Command::new("git")
        .args(["add", "unrelated.txt"])
        .current_dir(&sandbox.0)
        .status()
        .unwrap();
    assert!(add.success());
    assert!(sandbox
        .seeds(&["create", "--title", "Staged test issue"])
        .status
        .success());

    let sync_out = sandbox.seeds(&["--format", "json", "sync"]);
    assert!(
        !sync_out.status.success(),
        "sync should fail when unrelated staged files exist"
    );

    // Verify unrelated.txt is still staged and uncommitted
    let staged = std::process::Command::new("git")
        .args(["diff", "--cached", "--name-only"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    let staged_str = String::from_utf8_lossy(&staged.stdout);
    assert!(staged_str.lines().any(|l| l == "unrelated.txt"));
}

#[test]
fn nested_subdir_create_and_list() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let nested = sandbox.0.join("a/b/c");
    std::fs::create_dir_all(&nested).unwrap();

    let create_out = std::process::Command::new(env!("CARGO_BIN_EXE_seeds"))
        .args(["--format", "json", "create", "--title", "Nested issue"])
        .current_dir(&nested)
        .output()
        .unwrap();
    assert!(
        create_out.status.success(),
        "create from nested dir failed: {}",
        String::from_utf8_lossy(&create_out.stderr)
    );

    let list_out = std::process::Command::new(env!("CARGO_BIN_EXE_seeds"))
        .args(["--format", "json", "list"])
        .current_dir(&nested)
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let list_json: serde_json::Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let items = list_json["data"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["title"], "Nested issue");
}

#[test]
fn diff_from_subdirectory_rooted_store() {
    let sandbox = Sandbox::new();
    for args in [
        &["init"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
    ] {
        assert!(Command::new("git")
            .args(args)
            .current_dir(&sandbox.0)
            .status()
            .unwrap()
            .success());
    }
    let sub = sandbox.0.join("packages/app");
    fs::create_dir_all(&sub).unwrap();

    assert!(Command::new(env!("CARGO_BIN_EXE_seeds"))
        .args(["init"])
        .current_dir(&sub)
        .status()
        .unwrap()
        .success());
    assert!(Command::new(env!("CARGO_BIN_EXE_seeds"))
        .args(["create", "--title", "Initial issue"])
        .current_dir(&sub)
        .status()
        .unwrap()
        .success());

    assert!(Command::new("git")
        .args(["add", "-A"])
        .current_dir(&sandbox.0)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("git")
        .args(["commit", "-m", "initial"])
        .current_dir(&sandbox.0)
        .status()
        .unwrap()
        .success());

    assert!(Command::new(env!("CARGO_BIN_EXE_seeds"))
        .args(["create", "--title", "Added issue"])
        .current_dir(&sub)
        .status()
        .unwrap()
        .success());

    let diff_out = Command::new(env!("CARGO_BIN_EXE_seeds"))
        .args(["--format", "json", "diff"])
        .current_dir(&sub)
        .output()
        .unwrap();
    assert!(
        diff_out.status.success(),
        "diff failed: {}",
        String::from_utf8_lossy(&diff_out.stderr)
    );
    let diff_json: serde_json::Value = serde_json::from_slice(&diff_out.stdout).unwrap();
    assert_eq!(diff_json["data"]["added"].as_array().unwrap().len(), 1);
    assert_eq!(diff_json["data"]["removed"].as_array().unwrap().len(), 0);
    assert_eq!(diff_json["data"]["changed"].as_array().unwrap().len(), 0);
}

#[test]
fn sync_bail_does_not_leave_seeds_staged() {
    let sandbox = Sandbox::new();
    for args in [
        &["init"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
    ] {
        assert!(Command::new("git")
            .args(args)
            .current_dir(&sandbox.0)
            .status()
            .unwrap()
            .success());
    }
    assert!(sandbox.seeds(&["init"]).status.success());
    assert!(sandbox.seeds(&["sync"]).status.success());

    fs::write(sandbox.0.join("unrelated.txt"), "hello\n").unwrap();
    assert!(Command::new("git")
        .args(["add", "unrelated.txt"])
        .current_dir(&sandbox.0)
        .status()
        .unwrap()
        .success());
    assert!(sandbox
        .seeds(&["create", "--title", "Unstaged seeds issue"])
        .status
        .success());

    let sync_out = sandbox.seeds(&["--format", "json", "sync"]);
    assert!(!sync_out.status.success());

    let staged = Command::new("git")
        .args(["diff", "--cached", "--name-only"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    let staged_str = String::from_utf8_lossy(&staged.stdout);
    assert!(staged_str.lines().any(|l| l == "unrelated.txt"));
    assert!(
        !staged_str.lines().any(|l| l.starts_with(".seeds/")),
        "sync should not leave .seeds files staged on bail: {staged_str}"
    );
}

#[test]
fn piped_stdout_usage_error_without_robot_or_format() {
    let sandbox = Sandbox::new();
    let out = sandbox.seeds(&["update", "--type", "invalid", "sd-1"]);
    assert!(!out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);

    let quiet_out = sandbox.seeds(&["--quiet", "update", "--type", "invalid", "sd-1"]);
    assert!(!quiet_out.status.success());
    assert!(
        quiet_out.stdout.is_empty(),
        "expected empty stdout with --quiet, got: {}",
        String::from_utf8_lossy(&quiet_out.stdout)
    );
}

#[test]
fn graph_dot_quiet_and_update_invalid_type() {
    let sandbox = Sandbox::new();
    assert!(sandbox.seeds(&["init"]).status.success());
    let created = sandbox.seeds(&["--format", "json", "create", "--title", "Graph issue"]);
    assert!(created.status.success());
    let created_json: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created_json["data"]["id"].as_str().unwrap();

    let dot_quiet = sandbox.seeds(&["graph", "--dot", "--quiet"]);
    assert!(dot_quiet.status.success());
    assert!(
        dot_quiet.stdout.is_empty(),
        "expected empty stdout for graph --dot --quiet"
    );

    let invalid_update = sandbox.seeds(&["update", "--type", "invalid", id]);
    assert!(!invalid_update.status.success());
}

#[test]
fn merge_driver_handles_clean_merge_and_conflicts() {
    let sandbox = Sandbox::new();
    let base = sandbox.0.join("base.jsonl");
    let ours = sandbox.0.join("ours.jsonl");
    let theirs = sandbox.0.join("theirs.jsonl");

    // Clean 3-way merge: ours adds sd-3, theirs edits sd-1, theirs deletes sd-2
    fs::write(
        &base,
        concat!(
            r#"{"id":"sd-1","title":"One","status":"open"}"#,
            "\n",
            r#"{"id":"sd-2","title":"Two","status":"open"}"#,
            "\n",
        ),
    )
    .unwrap();
    fs::write(
        &ours,
        concat!(
            r#"{"id":"sd-1","title":"One","status":"open"}"#,
            "\n",
            r#"{"id":"sd-2","title":"Two","status":"open"}"#,
            "\n",
            r#"{"id":"sd-3","title":"Three","status":"open"}"#,
            "\n",
        ),
    )
    .unwrap();
    fs::write(
        &theirs,
        concat!(
            r#"{"id":"sd-1","title":"One updated","status":"open"}"#,
            "\n",
        ),
    )
    .unwrap();

    let clean = sandbox.seeds(&[
        "merge-driver",
        base.to_str().unwrap(),
        ours.to_str().unwrap(),
        theirs.to_str().unwrap(),
        ".seeds/issues.jsonl",
    ]);
    assert!(
        clean.status.success(),
        "expected clean merge to exit 0, stderr: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let merged = fs::read_to_string(&ours).unwrap();
    assert!(merged.contains("One updated"));
    assert!(merged.contains("sd-3"));
    assert!(!merged.contains("sd-2"));

    // Conflict: both ours and theirs edit sd-1 differently
    fs::write(&base, r#"{"id":"sd-1","title":"Base","status":"open"}"#.to_owned() + "\n").unwrap();
    fs::write(&ours, r#"{"id":"sd-1","title":"Ours","status":"open"}"#.to_owned() + "\n").unwrap();
    fs::write(&theirs, r#"{"id":"sd-1","title":"Theirs","status":"open"}"#.to_owned() + "\n")
        .unwrap();

    let conflict = sandbox.seeds(&[
        "merge-driver",
        base.to_str().unwrap(),
        ours.to_str().unwrap(),
        theirs.to_str().unwrap(),
    ]);
    assert_eq!(conflict.status.code(), Some(4));
}

#[test]
fn init_configures_gitattributes_and_git_merge_driver() {
    let sandbox = Sandbox::new();
    let git_init = Command::new("git")
        .args(["init"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    assert!(git_init.status.success());

    fs::write(
        sandbox.0.join(".gitattributes"),
        ".seeds/issues.jsonl merge=union\n.seeds/custom.jsonl merge=custom\n",
    )
    .unwrap();

    let init = sandbox.seeds(&["init"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );

    let gitattributes = fs::read_to_string(sandbox.0.join(".gitattributes")).unwrap();
    assert!(gitattributes.contains(".seeds/issues.jsonl merge=seeds-jsonl"));
    assert!(!gitattributes.contains("merge=union"));
    assert!(gitattributes.contains(".seeds/custom.jsonl merge=custom"));

    let driver = Command::new("git")
        .args(["config", "--get", "merge.seeds-jsonl.driver"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    assert!(driver.status.success());
    assert_eq!(
        String::from_utf8_lossy(&driver.stdout).trim(),
        "seeds merge-driver %O %A %B %P"
    );

    let name = Command::new("git")
        .args(["config", "--get", "merge.seeds-jsonl.name"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    assert!(name.status.success());
    assert_eq!(
        String::from_utf8_lossy(&name.stdout).trim(),
        "seeds JSONL 3-way merge by row id"
    );
}

#[test]
fn doctor_reports_merge_strategy_status() {
    let sandbox = Sandbox::new();
    let git_init = Command::new("git")
        .args(["init"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    assert!(git_init.status.success());

    assert!(sandbox.seeds(&["init"]).status.success());

    let ok_out = sandbox.seeds(&["--format", "json", "doctor"]);
    assert!(ok_out.status.success());
    let ok_json: serde_json::Value = serde_json::from_slice(&ok_out.stdout).unwrap();
    assert_eq!(ok_json["data"]["mergeStrategy"]["status"], "ok");
    assert_eq!(ok_json["data"]["mergeStrategy"]["attribute"], "seeds-jsonl");
    assert_eq!(
        ok_json["data"]["mergeStrategy"]["driver"],
        "seeds merge-driver %O %A %B %P"
    );

    fs::write(
        sandbox.0.join(".gitattributes"),
        ".seeds/issues.jsonl merge=union\n",
    )
    .unwrap();
    let union_out = sandbox.seeds(&["--format", "json", "doctor"]);
    assert!(union_out.status.success());
    let union_json: serde_json::Value = serde_json::from_slice(&union_out.stdout).unwrap();
    assert_eq!(union_json["data"]["mergeStrategy"]["status"], "merge=union");
}
