//! SigmaOS udevd — device event and rule manager.
//!
//! Models udev-style device events and rules: rules match device
//! attributes and apply assignments (permissions, symlinks, program runs).

#![forbid(unsafe_code)]

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use thiserror::Error;

/// Errors that can occur in device event operations.
#[derive(Debug, Error)]
pub enum UdevdError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("Rule not found: {0}")]
    RuleNotFound(String),
    #[error("Invalid rule: {0}")]
    InvalidRule(String),
}

/// Type of device event.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum EventAction {
    /// Device has been added.
    Add,
    /// Device has been removed.
    Remove,
    /// Device attributes have changed.
    Change,
    /// Device is being unbound from its driver.
    Unbind,
    /// Device has been bound to a driver.
    Bind,
    /// Synthetic coldplug event at daemon start.
    Coldplug,
}

/// A device present in the system (or observed via an event).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Stable device path, e.g. `/dev/sda1` or `pci-0000:00:1f.2-ata-1`.
    pub devpath: String,
    /// Kernel device name, e.g. `sda1`, `eth0`.
    pub devname: Option<String>,
    /// Subsystem, e.g. `block`, `net`, `input`, `tty`.
    pub subsystem: String,
    /// Device driver bound to the device, if any.
    pub driver: Option<String>,
    /// Device attributes as key/value pairs.
    pub attrs: HashMap<String, String>,
    /// Filesystem permissions (octal string, e.g. "0660").
    pub mode: Option<String>,
    /// Owner user name.
    pub owner: Option<String>,
    /// Group name.
    pub group: Option<String>,
    /// Additional symlinks to create in `/dev`.
    pub symlinks: Vec<String>,
    /// Programs to run on events for this device.
    pub run_programs: Vec<String>,
    /// When the device was first seen.
    pub first_seen: DateTime<Utc>,
    /// When the device was last updated.
    pub last_seen: DateTime<Utc>,
}

/// A recorded device event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceEvent {
    /// When the event occurred.
    pub at: DateTime<Utc>,
    /// Action performed.
    pub action: EventAction,
    /// Device path the event applies to.
    pub devpath: String,
    /// Subsystem of the device.
    pub subsystem: String,
    /// Whether the event was handled successfully.
    pub handled: bool,
}

/// Match conditions for a udev rule. All present conditions must match.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuleMatch {
    /// Subsystem must equal this value.
    pub subsystem: Option<String>,
    /// Kernel name must equal this value.
    pub kernel: Option<String>,
    /// Attribute key/value that must match.
    pub attr: Option<(String, String)>,
    /// Driver name that must match.
    pub driver: Option<String>,
    /// Event action that triggers the rule (None = any).
    pub action: Option<EventAction>,
}

/// A udev-style rule: match conditions plus assignments.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UdevRule {
    /// Unique rule identifier.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Match conditions.
    pub matcher: RuleMatch,
    /// Mode to assign to matching devices.
    pub mode: Option<String>,
    /// Owner to assign.
    pub owner: Option<String>,
    /// Group to assign.
    pub group: Option<String>,
    /// Symlinks to create.
    pub symlinks: Vec<String>,
    /// Programs to execute on match.
    pub run: Vec<String>,
    /// Whether the rule is enabled.
    pub enabled: bool,
    /// Priority (lower runs first).
    pub priority: i32,
    /// When the rule was created.
    pub created_at: DateTime<Utc>,
}

impl UdevRule {
    /// Creates a new rule.
    pub fn new(id: String, name: String, matcher: RuleMatch) -> Result<Self, UdevdError> {
        if id.is_empty() || name.is_empty() {
            return Err(UdevdError::InvalidRule("id and name required".into()));
        }
        Ok(Self {
            id,
            name,
            matcher,
            mode: None,
            owner: None,
            group: None,
            symlinks: Vec::new(),
            run: Vec::new(),
            enabled: true,
            priority: 50,
            created_at: Utc::now(),
        })
    }

    /// Checks whether this rule matches a device for a given action.
    pub fn matches(&self, device: &DeviceInfo, action: &EventAction) -> bool {
        if !self.enabled {
            return false;
        }
        if let Some(a) = &self.matcher.action {
            if a != action {
                return false;
            }
        }
        if let Some(sub) = &self.matcher.subsystem {
            if sub != &device.subsystem {
                return false;
            }
        }
        if let Some(k) = &self.matcher.kernel {
            match &device.devname {
                Some(name) if name == k => {}
                _ => return false,
            }
        }
        if let Some((key, val)) = &self.matcher.attr {
            match device.attrs.get(key) {
                Some(v) if v == val => {}
                _ => return false,
            }
        }
        if let Some(drv) = &self.matcher.driver {
            match &device.driver {
                Some(d) if d == drv => {}
                _ => return false,
            }
        }
        true
    }
}

/// Result of processing a device event through matching rules.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppliedActions {
    /// Rules that matched, in priority order.
    pub matched_rules: Vec<String>,
    /// Programs requested to run.
    pub programs: Vec<String>,
    /// Symlinks requested.
    pub symlinks: Vec<String>,
    /// Final mode if any rule assigned one.
    pub mode: Option<String>,
    /// Final owner if any rule assigned one.
    pub owner: Option<String>,
    /// Final group if any rule assigned one.
    pub group: Option<String>,
}

/// udevd state and manager.
pub struct UdevdManager {
    /// Known devices keyed by devpath.
    pub devices: HashMap<String, DeviceInfo>,
    /// Configured rules keyed by id.
    pub rules: HashMap<String, UdevRule>,
    /// Recorded events (bounded).
    pub events: Vec<DeviceEvent>,
    /// Whether the daemon is running.
    pub running: bool,
    /// State file path.
    pub state_path: PathBuf,
}

const MAX_EVENTS: usize = 512;

impl UdevdManager {
    /// Creates a new manager, loading state if present.
    pub fn new(state_path: PathBuf) -> Result<Self, UdevdError> {
        let mut devices = HashMap::new();
        let mut rules = HashMap::new();
        let mut events = Vec::new();
        let mut running = false;

        if state_path.exists() {
            #[derive(Deserialize)]
            struct Persist {
                devices: Vec<DeviceInfo>,
                rules: Vec<UdevRule>,
                events: Vec<DeviceEvent>,
                running: bool,
            }
            let content = fs::read_to_string(&state_path)?;
            if let Ok(p) = serde_json::from_str::<Persist>(&content) {
                for d in p.devices {
                    devices.insert(d.devpath.clone(), d);
                }
                for r in p.rules {
                    rules.insert(r.id.clone(), r);
                }
                events = p.events;
                running = p.running;
            }
        }

        Ok(Self {
            devices,
            rules,
            events,
            running,
            state_path,
        })
    }

    /// Persists state to disk.
    pub fn save(&self) -> Result<(), UdevdError> {
        #[derive(Serialize)]
        struct Persist<'a> {
            devices: Vec<&'a DeviceInfo>,
            rules: Vec<&'a UdevRule>,
            events: &'a [DeviceEvent],
            running: bool,
        }
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let p = Persist {
            devices: self.devices.values().collect(),
            rules: self.rules.values().collect(),
            events: &self.events,
            running: self.running,
        };
        fs::write(&self.state_path, serde_json::to_string_pretty(&p)?)?;
        Ok(())
    }

    /// Registers or updates a device (coldplug or add).
    pub fn register_device(&mut self, device: DeviceInfo) -> Result<(), UdevdError> {
        let now = Utc::now();
        let devpath = device.devpath.clone();
        let subsystem = device.subsystem.clone();
        self.devices.insert(devpath.clone(), device);
        self.push_event(EventAction::Add, &devpath, &subsystem, true);
        let _ = now;
        Ok(())
    }

    /// Removes a device.
    pub fn remove_device(&mut self, devpath: &str) -> Result<bool, UdevdError> {
        let removed = self.devices.remove(devpath);
        if let Some(d) = &removed {
            self.push_event(EventAction::Remove, devpath, &d.subsystem.clone(), true);
        }
        Ok(removed.is_some())
    }

    /// Gets a device by path.
    pub fn get_device(&self, devpath: &str) -> Option<&DeviceInfo> {
        self.devices.get(devpath)
    }

    /// Lists all devices, optionally filtered by subsystem.
    pub fn list_devices(&self, subsystem: Option<&str>) -> Vec<&DeviceInfo> {
        self.devices
            .values()
            .filter(|d| subsystem.map_or(true, |s| d.subsystem == s))
            .collect()
    }

    /// Adds a rule.
    pub fn add_rule(&mut self, rule: UdevRule) -> Result<(), UdevdError> {
        self.rules.insert(rule.id.clone(), rule);
        Ok(())
    }

    /// Removes a rule.
    pub fn remove_rule(&mut self, id: &str) -> bool {
        self.rules.remove(id).is_some()
    }

    /// Lists rules sorted by priority.
    pub fn list_rules(&self) -> Vec<&UdevRule> {
        let mut v: Vec<&UdevRule> = self.rules.values().collect();
        v.sort_by_key(|r| r.priority);
        v
    }

    /// Processes an event for a device: updates state and computes actions.
    pub fn process_event(
        &mut self,
        devpath: &str,
        action: EventAction,
    ) -> Result<AppliedActions, UdevdError> {
        let device = match self.devices.get(devpath) {
            Some(d) => d.clone(),
            None => return Err(UdevdError::RuleNotFound(format!("device {}", devpath))),
        };

        let mut applied = AppliedActions {
            matched_rules: Vec::new(),
            programs: Vec::new(),
            symlinks: Vec::new(),
            mode: None,
            owner: None,
            group: None,
        };

        for rule in self.list_rules() {
            if rule.matches(&device, &action) {
                applied.matched_rules.push(rule.id.clone());
                applied.programs.extend(rule.run.iter().cloned());
                applied.symlinks.extend(rule.symlinks.iter().cloned());
                if let Some(m) = &rule.mode {
                    applied.mode = Some(m.clone());
                }
                if let Some(o) = &rule.owner {
                    applied.owner = Some(o.clone());
                }
                if let Some(g) = &rule.group {
                    applied.group = Some(g.clone());
                }
            }
        }

        if let Some(d) = self.devices.get_mut(devpath) {
            d.last_seen = Utc::now();
            if let Some(m) = &applied.mode {
                d.mode = Some(m.clone());
            }
            if let Some(o) = &applied.owner {
                d.owner = Some(o.clone());
            }
            if let Some(g) = &applied.group {
                d.group = Some(g.clone());
            }
            for s in &applied.symlinks {
                if !d.symlinks.contains(s) {
                    d.symlinks.push(s.clone());
                }
            }
            for p in &applied.programs {
                if !d.run_programs.contains(p) {
                    d.run_programs.push(p.clone());
                }
            }
        }

        self.push_event(action, devpath, &device.subsystem, true);
        Ok(applied)
    }

    /// Starts the daemon (marks running).
    pub fn start(&mut self) {
        self.running = true;
    }

    /// Stops the daemon.
    pub fn stop(&mut self) {
        self.running = false;
    }

    fn push_event(&mut self, action: EventAction, devpath: &str, subsystem: &str, handled: bool) {
        self.events.push(DeviceEvent {
            at: Utc::now(),
            action,
            devpath: devpath.to_string(),
            subsystem: subsystem.to_string(),
            handled,
        });
        if self.events.len() > MAX_EVENTS {
            let drop = self.events.len() - MAX_EVENTS;
            self.events.drain(0..drop);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn device(devpath: &str, subsystem: &str) -> DeviceInfo {
        let mut attrs = HashMap::new();
        attrs.insert("vendor".to_string(), "sigma".to_string());
        DeviceInfo {
            devpath: devpath.to_string(),
            devname: Some("sda1".to_string()),
            subsystem: subsystem.to_string(),
            driver: Some("sd_mod".to_string()),
            attrs,
            mode: None,
            owner: None,
            group: None,
            symlinks: Vec::new(),
            run_programs: Vec::new(),
            first_seen: Utc::now(),
            last_seen: Utc::now(),
        }
    }

    #[test]
    fn test_rule_creation() {
        let rule = UdevRule::new(
            "disk-perms".to_string(),
            "Disk permissions".to_string(),
            RuleMatch {
                subsystem: Some("block".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rule.id, "disk-perms");
        assert!(rule.enabled);
        assert_eq!(rule.priority, 50);
    }

    #[test]
    fn test_rule_matching_subsystem() {
        let rule = UdevRule::new(
            "r1".to_string(),
            "block rule".to_string(),
            RuleMatch {
                subsystem: Some("block".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        let dev = device("/dev/sda1", "block");
        assert!(rule.matches(&dev, &EventAction::Add));

        let dev2 = device("/dev/tty0", "tty");
        assert!(!rule.matches(&dev2, &EventAction::Add));
    }

    #[test]
    fn test_rule_matching_attr() {
        let rule = UdevRule::new(
            "r2".to_string(),
            "vendor rule".to_string(),
            RuleMatch {
                attr: Some(("vendor".to_string(), "sigma".to_string())),
                ..Default::default()
            },
        )
        .unwrap();
        let dev = device("/dev/sda1", "block");
        assert!(rule.matches(&dev, &EventAction::Add));

        let mut dev2 = device("/dev/sdb1", "block");
        dev2.attrs.insert("vendor".to_string(), "other".to_string());
        assert!(!rule.matches(&dev2, &EventAction::Add));
    }

    #[test]
    fn test_rule_matching_action() {
        let rule = UdevRule::new(
            "r3".to_string(),
            "add-only".to_string(),
            RuleMatch {
                action: Some(EventAction::Add),
                ..Default::default()
            },
        )
        .unwrap();
        let dev = device("/dev/sda1", "block");
        assert!(rule.matches(&dev, &EventAction::Add));
        assert!(!rule.matches(&dev, &EventAction::Remove));
    }

    #[test]
    fn test_manager_register_and_list() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().join("udevd.json");
        let mut mgr = UdevdManager::new(path).unwrap();
        mgr.register_device(device("/dev/sda1", "block")).unwrap();
        mgr.register_device(device("/dev/tty0", "tty")).unwrap();

        assert_eq!(mgr.list_devices(None).len(), 2);
        assert_eq!(mgr.list_devices(Some("block")).len(), 1);
        assert!(mgr.get_device("/dev/sda1").is_some());
    }

    #[test]
    fn test_process_event_applies_rule() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().join("udevd.json");
        let mut mgr = UdevdManager::new(path).unwrap();
        mgr.register_device(device("/dev/sda1", "block")).unwrap();

        let mut rule = UdevRule::new(
            "disk-rule".to_string(),
            "disk rule".to_string(),
            RuleMatch {
                subsystem: Some("block".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        rule.mode = Some("0660".to_string());
        rule.owner = Some("disk".to_string());
        rule.symlinks = vec!["disk/by-id/sda".to_string()];
        rule.run = vec!["/usr/bin/disk-setup".to_string()];
        mgr.add_rule(rule).unwrap();

        let applied = mgr.process_event("/dev/sda1", EventAction::Add).unwrap();
        assert_eq!(applied.matched_rules, vec!["disk-rule"]);
        assert_eq!(applied.mode, Some("0660".to_string()));

        let dev = mgr.get_device("/dev/sda1").unwrap();
        assert_eq!(dev.mode, Some("0660".to_string()));
        assert!(dev.symlinks.contains(&"disk/by-id/sda".to_string()));
    }

    #[test]
    fn test_remove_device() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().join("udevd.json");
        let mut mgr = UdevdManager::new(path).unwrap();
        mgr.register_device(device("/dev/sda1", "block")).unwrap();
        assert!(mgr.remove_device("/dev/sda1").unwrap());
        assert!(!mgr.remove_device("/dev/sda1").unwrap());
    }

    #[test]
    fn test_persistence() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().join("udevd.json");
        let mut mgr = UdevdManager::new(path.clone()).unwrap();
        mgr.register_device(device("/dev/sda1", "block")).unwrap();
        mgr.save().unwrap();

        let loaded = UdevdManager::new(path).unwrap();
        assert_eq!(loaded.devices.len(), 1);
        assert!(loaded.get_device("/dev/sda1").is_some());
    }

    #[test]
    fn test_rule_priority_ordering() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().join("udevd.json");
        let mut mgr = UdevdManager::new(path).unwrap();

        let mut r1 =
            UdevRule::new("r1".to_string(), "low".to_string(), RuleMatch::default()).unwrap();
        r1.priority = 100;
        let mut r2 =
            UdevRule::new("r2".to_string(), "high".to_string(), RuleMatch::default()).unwrap();
        r2.priority = 10;
        mgr.add_rule(r1).unwrap();
        mgr.add_rule(r2).unwrap();

        let rules = mgr.list_rules();
        assert_eq!(rules[0].id, "r2");
        assert_eq!(rules[1].id, "r1");
    }

    #[test]
    fn test_disabled_rule_no_match() {
        let mut rule =
            UdevRule::new("r".to_string(), "x".to_string(), RuleMatch::default()).unwrap();
        rule.enabled = false;
        let dev = device("/dev/sda1", "block");
        assert!(!rule.matches(&dev, &EventAction::Add));
    }

    #[test]
    fn test_start_stop() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().join("udevd.json");
        let mut mgr = UdevdManager::new(path).unwrap();
        assert!(!mgr.running);
        mgr.start();
        assert!(mgr.running);
        mgr.stop();
        assert!(!mgr.running);
    }
}
