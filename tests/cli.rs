// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use std::process::Command;

#[test]
fn help_prints_usage_and_succeeds() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_sigmaos-udevd");

    // Act
    let out = Command::new(bin).arg("--help").output().expect("spawn bin");

    // Assert
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Usage:"));
}

#[test]
fn add_device_rule_and_event_lifecycle_in_isolated_state() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_sigmaos-udevd");
    let tmp = tempfile::tempdir().expect("tempdir");

    // Act
    let add_dev = Command::new(bin)
        .env("XDG_STATE_HOME", tmp.path())
        .args(["add-device", "/devices/test0", "block", "sda", "sd"])
        .output()
        .expect("add-device");
    let add_rule = Command::new(bin)
        .env("XDG_STATE_HOME", tmp.path())
        .args(["add-rule", "r1", "block-rule", "block"])
        .output()
        .expect("add-rule");
    let ev = Command::new(bin)
        .env("XDG_STATE_HOME", tmp.path())
        .args(["event", "/devices/test0", "add"])
        .output()
        .expect("event");
    let rules = Command::new(bin)
        .env("XDG_STATE_HOME", tmp.path())
        .arg("rules")
        .output()
        .expect("rules");

    // Assert
    assert!(
        add_dev.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&add_dev.stderr)
    );
    assert!(
        add_rule.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&add_rule.stderr)
    );
    assert!(
        ev.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&ev.stderr)
    );
    let rules_out = String::from_utf8_lossy(&rules.stdout);
    assert!(rules_out.contains("r1 [block-rule]"), "rules={rules_out}");
    assert!(
        !rules_out.contains("name="),
        "duplicate name should be removed: {rules_out}"
    );
}

#[test]
fn invalid_event_action_fails_fast() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_sigmaos-udevd");
    let tmp = tempfile::tempdir().expect("tempdir");

    // Act
    let out = Command::new(bin)
        .env("XDG_STATE_HOME", tmp.path())
        .args(["event", "/devices/test0", "bogus-action"])
        .output()
        .expect("event");

    // Assert
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Unknown event action: bogus-action"),
        "stderr={stderr}"
    );
}
