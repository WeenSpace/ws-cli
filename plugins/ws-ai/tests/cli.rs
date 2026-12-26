use std::fs;
use std::path::Path;
use std::process::Command;

fn run(home: &Path, args: &[&str]) {
    let output = Command::new(env!("CARGO_BIN_EXE_ws-plugin-ai"))
        .env("HOME", home)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "command {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn exports_skills_rules_and_agents_to_supported_tools() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let skill = root.join("source");
    let workspace = root.join("workspace");
    let catalog = root.join("catalog");
    let agent_home = root.join("agents");
    fs::create_dir(&skill).unwrap();
    fs::create_dir(&workspace).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: review\ndescription: Review changes\n---\nReview carefully.\n",
    )
    .unwrap();
    fs::write(skill.join("reference.md"), "Reference\n").unwrap();
    let rule = root.join("rule.md");
    fs::write(&rule, "Run tests.\n").unwrap();
    let catalog_arg = catalog.to_str().unwrap();
    let workspace_arg = workspace.to_str().unwrap();
    run(
        root,
        &[
            "--catalog",
            catalog_arg,
            "skill",
            "add",
            "review",
            skill.to_str().unwrap(),
        ],
    );
    run(
        root,
        &[
            "--catalog",
            catalog_arg,
            "rule",
            "add",
            "testing",
            rule.to_str().unwrap(),
        ],
    );
    for (target, skill_path, rule_path) in [
        ("claude", ".claude/skills", ".claude/rules/testing.md"),
        ("codex", ".agents/skills", "AGENTS.md"),
        (
            "copilot",
            ".github/skills",
            ".github/instructions/testing.instructions.md",
        ),
        ("gemini", ".gemini/skills", "GEMINI.md"),
        ("cursor", ".cursor/skills", ".cursor/rules/testing.mdc"),
    ] {
        run(
            root,
            &[
                "--catalog",
                catalog_arg,
                "-w",
                workspace_arg,
                "skill",
                "copy",
                "review",
                "--target",
                target,
            ],
        );
        run(
            root,
            &[
                "--catalog",
                catalog_arg,
                "-w",
                workspace_arg,
                "rule",
                "copy",
                "testing",
                "--target",
                target,
            ],
        );
        assert!(
            workspace
                .join(skill_path)
                .join("review/reference.md")
                .exists()
        );
        assert!(
            fs::read_to_string(workspace.join(rule_path))
                .unwrap()
                .contains("Run tests.")
        );
    }

    let agent_home_arg = agent_home.to_str().unwrap();
    run(
        root,
        &[
            "--agent-home",
            agent_home_arg,
            "agent",
            "generate",
            "reviewer",
            "--industry",
            "technology",
            "--role",
            "reviewer",
        ],
    );
    run(
        root,
        &[
            "--agent-home",
            agent_home_arg,
            "-w",
            workspace_arg,
            "agent",
            "copy",
            "reviewer",
            "--target",
            "claude",
        ],
    );
    assert!(workspace.join(".claude/agents/reviewer.md").exists());
}

#[test]
fn multi_workspace_copy_reports_failure_and_continues() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = root.join("first");
    let second = root.join("second");
    let catalog = root.join("catalog");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    fs::write(first.join("AGENTS.md"), "existing").unwrap();
    let rule = root.join("rule.md");
    fs::write(&rule, "Run tests.\n").unwrap();
    let config = root.join("config.toml");
    fs::write(
        &config,
        format!(
            "[workspace_profiles.a]\npath = {:?}\n[workspace_profiles.b]\npath = {:?}\n",
            first.to_str().unwrap(),
            second.to_str().unwrap()
        ),
    )
    .unwrap();
    run(
        root,
        &[
            "--catalog",
            catalog.to_str().unwrap(),
            "rule",
            "add",
            "testing",
            rule.to_str().unwrap(),
        ],
    );
    let output = Command::new(env!("CARGO_BIN_EXE_ws-plugin-ai"))
        .env("HOME", root)
        .args([
            "--catalog",
            catalog.to_str().unwrap(),
            "--config",
            config.to_str().unwrap(),
            "--all-workspaces",
            "rule",
            "copy",
            "testing",
            "--target",
            "codex",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("1 of 2"));
    assert_eq!(
        fs::read_to_string(first.join("AGENTS.md")).unwrap(),
        "existing"
    );
    assert_eq!(
        fs::read_to_string(second.join("AGENTS.md")).unwrap(),
        "Run tests.\n"
    );
}
