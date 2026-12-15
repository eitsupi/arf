//! Real fish completion through the script `arf completions fish` prints.
//!
//! The script asks the arf on PATH for candidates on every Tab, so these tests
//! put the built binary and a fake rig on PATH and drive `complete -C` in a
//! clean fish. They are skipped when fish is not installed, unless
//! `ARF_REQUIRE_FISH` is non-empty, which Linux CI sets so that the suite
//! cannot pass by skipping them.

use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A directory holding arf, a fake rig, and the generated fish script.
struct FishFixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    path: std::ffi::OsString,
    script: PathBuf,
    rig_log: PathBuf,
    rig_versions: PathBuf,
}

impl FishFixture {
    fn new() -> Self {
        let dir = tempfile::TempDir::new().expect("failed to create fixture directory");
        let root = dir.path().to_path_buf();
        let bin = root.join("bin");
        std::fs::create_dir(&bin).unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_arf"), bin.join("arf")).unwrap();

        let rig_log = root.join("rig.log");
        let rig_versions = root.join("rig-versions.json");
        std::fs::write(&rig_log, "").unwrap();
        write_rig_versions(&rig_versions, &[("4.5.2", &["release"])]);
        common::write_executable(
            &bin.join("rig"),
            format!(
                r#"#!/bin/sh
echo "$*" >> '{log}'
case "$1" in
  --version) echo "RIG -- The R Installation Manager 0.7.1" ;;
  list) cat '{versions}' ;;
esac
"#,
                log = rig_log.display(),
                versions = rig_versions.display(),
            ),
        )
        .unwrap();

        let mut path = bin.into_os_string();
        if let Some(inherited) = std::env::var_os("PATH") {
            path.push(":");
            path.push(inherited);
        }

        // A directory whose files a path completion should offer.
        std::fs::create_dir(root.join("work")).unwrap();
        std::fs::write(root.join("work").join("arf-config.toml"), "").unwrap();

        let script = root.join("arf.fish");
        let fixture = Self {
            _dir: dir,
            root,
            path,
            script,
            rig_log,
            rig_versions,
        };
        let output = fixture
            .command("arf")
            .args(["completions", "fish"])
            .output()
            .expect("failed to run arf completions fish");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::write(&fixture.script, &output.stdout).unwrap();
        fixture
    }

    fn command(&self, program: &str) -> Command {
        let mut command = common::sanitized_arf_command_at(Path::new(program));
        command
            .env("PATH", &self.path)
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .current_dir(self.root.join("work"));
        command
    }

    /// The candidate words fish offers for `line`, without descriptions.
    fn complete(&self, line: &str) -> Vec<String> {
        let output = self
            .command("fish")
            .args(["--no-config", "-c"])
            .arg(r#"source $argv[1]; complete -C $argv[2]"#)
            .arg(&self.script)
            .arg(line)
            .output()
            .expect("failed to run fish");
        assert!(
            output.status.success(),
            "fish failed for {line:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|candidate| candidate.split('\t').next().unwrap_or("").to_owned())
            .collect()
    }

    fn rig_calls(&self) -> String {
        std::fs::read_to_string(&self.rig_log).unwrap()
    }
}

fn write_rig_versions(path: &Path, versions: &[(&str, &[&str])]) {
    let entries: Vec<String> = versions
        .iter()
        .map(|(name, aliases)| {
            let aliases: Vec<String> = aliases.iter().map(|alias| format!(r#""{alias}""#)).collect();
            format!(
                r#"{{"name": "{name}", "default": false, "version": "{name}", "aliases": [{}], "path": "/opt/R/{name}", "binary": "/opt/R/{name}/bin/R"}}"#,
                aliases.join(", ")
            )
        })
        .collect();
    std::fs::write(path, format!("[{}]", entries.join(", "))).unwrap();
}

fn fish_available() -> bool {
    let available = Command::new("fish")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    if !available {
        assert!(
            std::env::var_os("ARF_REQUIRE_FISH").is_none_or(|value| value.is_empty()),
            "ARF_REQUIRE_FISH is set but fish is not installed"
        );
        eprintln!("skipping: fish is not installed");
    }
    available
}

#[track_caller]
fn assert_offers(candidates: &[String], expected: &[&str], line: &str) {
    for word in expected {
        assert!(
            candidates.iter().any(|candidate| candidate == word),
            "{line:?} should offer {word:?}: {candidates:?}"
        );
    }
}

#[track_caller]
fn assert_omits(candidates: &[String], unexpected: &[&str], line: &str) {
    for word in unexpected {
        assert!(
            !candidates.iter().any(|candidate| candidate == word),
            "{line:?} should not offer {word:?}: {candidates:?}"
        );
    }
}

#[test]
fn test_fish_completes_commands_options_values_and_paths() {
    if !fish_available() {
        return;
    }
    let fish = FishFixture::new();
    let subcommands = ["completions", "config", "headless", "history", "ipc", "r"];

    // Subcommands, also after a value-taking long option. With clap's static
    // script, --r-home and --r-provider broke these and fish offered files.
    for line in ["arf ", "arf --r-home /tmp ", "arf --r-provider pixi "] {
        let candidates = fish.complete(line);
        assert_offers(&candidates, &subcommands, line);
        assert_omits(&candidates, &["arf-config.toml"], line);
    }
    assert_offers(&fish.complete("arf r"), &["r"], "arf r");
    assert_eq!(fish.complete("arf r "), ["resolve"], "arf r ");

    // Nested subcommands and their options.
    assert_offers(
        &fish.complete("arf ipc r-help "),
        &["search", "show"],
        "arf ipc r-help ",
    );
    assert_offers(
        &fish.complete("arf r resolve --"),
        &["--r-home", "--with-r-version", "--r-provider", "--config"],
        "arf r resolve --",
    );

    // Option names, without hidden ones.
    let line = "arf --";
    let candidates = fish.complete(line);
    assert_offers(&candidates, &["--eval", "--vanilla", "--no-environ"], line);
    assert_omits(
        &candidates,
        &["--no-r-auto-discovery", "--slave", "--args", "--max-ppsize"],
        line,
    );
    let line = "arf headless --no-r";
    let candidates = fish.complete(line);
    assert_offers(&candidates, &["--no-r-source-overrides"], line);
    assert_omits(&candidates, &["--no-r-auto-discovery"], line);

    // Option values.
    for (line, expected) in [
        ("arf --r-provider ", &["pixi", "rig-project"][..]),
        ("arf headless --r-provider ", &["pixi", "rig-project"]),
        ("arf --reprex ", &["off", "on", "format"]),
        ("arf history import --from ", &["radian", "r", "arf"]),
        (
            "arf completions ",
            &["bash", "elvish", "fish", "powershell", "zsh"],
        ),
    ] {
        assert_offers(&fish.complete(line), expected, line);
    }

    // Paths fall through to fish's file completion.
    for line in ["arf --config arf-c", "arf headless --log-file arf-c"] {
        assert_offers(&fish.complete(line), &["arf-config.toml"], line);
    }

    assert_eq!(
        fish.rig_calls(),
        "",
        "only an R version completion may ask rig"
    );
}

#[test]
fn test_fish_asks_rig_only_for_r_versions() {
    if !fish_available() {
        return;
    }
    let fish = FishFixture::new();
    assert_eq!(
        fish.rig_calls(),
        "",
        "generating the script must not ask rig"
    );

    fish.complete("arf ");
    fish.complete("arf headless --");
    assert_eq!(fish.rig_calls(), "", "other completions must not ask rig");

    for line in [
        "arf --with-r-version ",
        "arf headless --with-r-version ",
        "arf r resolve --with-r-version ",
    ] {
        let candidates = fish.complete(line);
        assert_offers(&candidates, &["default", "4.5.2", "release"], line);
        assert_omits(&candidates, &["arf-config.toml"], line);
    }
    assert!(
        fish.rig_calls().contains("list --json"),
        "R version completion should ask rig: {}",
        fish.rig_calls()
    );

    // A newly installed R version is offered by the same script.
    write_rig_versions(
        &fish.rig_versions,
        &[("4.5.2", &["release"]), ("4.6.0", &["devel"])],
    );
    let line = "arf --with-r-version 4.6";
    assert_offers(&fish.complete(line), &["4.6.0"], line);
}
