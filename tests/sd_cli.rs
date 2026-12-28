use std::{fs, path::PathBuf, process::Command, time::SystemTime};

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

    fn sd(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_sd"))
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
fn upstream_jsonl_ingests_and_mutations_preserve_schema_and_rebuild_index() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.0.join(".seeds")).unwrap();
    fs::write(
        sandbox.0.join(".seeds/issues.jsonl"),
        include_str!("fixtures/upstream-issue.jsonl"),
    )
    .unwrap();

    let init = sandbox.sd(&["init"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let created = sandbox.sd(&[
        "--json",
        "create",
        "--title",
        "new issue",
        "--labels",
        "rust",
    ]);
    assert!(created.status.success());
    assert!(sandbox.sd(&["list", "--status", "open"]).status.success());
    assert!(sandbox.sd(&["show", "seeds-0tk"]).status.success());
    assert!(
        sandbox
            .sd(&[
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
            .sd(&["dep", "add", &id, "seeds-0tk"])
            .status
            .success()
    );
    assert!(
        sandbox
            .sd(&["dep", "rm", &id, "seeds-0tk"])
            .status
            .success()
    );
    assert!(
        sandbox
            .sd(&["dep", "add", &id, "seeds-0tk"])
            .status
            .success()
    );
    assert!(
        sandbox
            .sd(&["label", "add", &id, "triage"])
            .status
            .success()
    );
    assert!(sandbox.sd(&["label", "rm", &id, "triage"]).status.success());
    assert!(
        sandbox
            .sd(&["label", "add", &id, "triage"])
            .status
            .success()
    );
    assert!(sandbox.sd(&["triage"]).status.success());
    assert!(sandbox.sd(&["graph"]).status.success());
    assert!(sandbox.sd(&["close", "seeds-0tk"]).status.success());
    assert!(
        !sandbox
            .sd(&["dep", "add", "seeds-0tk", &id])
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
}
