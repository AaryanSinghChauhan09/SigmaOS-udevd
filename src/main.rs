// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! sigmaos-udevd — SigmaOS device event daemon CLI.

use sigmaos_udevd::{EventAction, RuleMatch, UdevRule, UdevdManager};
use std::collections::HashMap;

use std::path::PathBuf;
use std::process;

fn state_path() -> PathBuf {
    dirs::state_dir()
        .map(|p| p.join("sigmaos/udevd.json"))
        .unwrap_or_else(|| PathBuf::from("/var/lib/sigmaos/udevd.json"))
}

fn parse_action(s: &str) -> Option<EventAction> {
    match s {
        "add" => Some(EventAction::Add),
        "remove" => Some(EventAction::Remove),
        "change" => Some(EventAction::Change),
        "unbind" => Some(EventAction::Unbind),
        "bind" => Some(EventAction::Bind),
        "coldplug" => Some(EventAction::Coldplug),
        _ => None,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && (args[1] == "--help" || args[1] == "-h") {
        println!("Usage: {} <command> [args]", args[0]);
        println!("Commands: devices, get, add-device, remove-device, event, rules, add-rule, remove-rule, start, stop, path");
        return Ok(());
    }
    if args.len() < 2 {
        eprintln!("Usage: {} <command> [args]", args[0]);
        eprintln!("Commands:");
        eprintln!("  devices [subsystem]       List devices");
        eprintln!("  get <devpath>            Show device info");
        eprintln!("  add-device <devpath> <subsystem> [devname] [driver]");
        eprintln!("  remove-device <devpath>  Remove a device");
        eprintln!("  event <devpath> <action> Process an event");
        eprintln!("  rules                    List rules");
        eprintln!("  add-rule <id> <name> [subsystem] [key=val]");
        eprintln!("  remove-rule <id>         Remove a rule");
        eprintln!("  start | stop             Control daemon");
        eprintln!("  path                     Show state path");
        process::exit(1);
    }

    let mut mgr = UdevdManager::new(state_path())?;

    match args[1].as_str() {
        "devices" => {
            let sub = args.get(2).map(|s| s.as_str());
            for d in mgr.list_devices(sub) {
                println!(
                    "{} [{}] name={:?} driver={:?} mode={:?} symlinks={}",
                    d.devpath,
                    d.subsystem,
                    d.devname,
                    d.driver,
                    d.mode,
                    d.symlinks.len()
                );
            }
        }
        "get" => {
            if args.len() < 3 {
                eprintln!("Usage: {} get <devpath>", args[0]);
                process::exit(1);
            }
            match mgr.get_device(&args[2]) {
                Some(d) => {
                    println!("{}", serde_json::to_string_pretty(d)?);
                }
                None => {
                    eprintln!("Device not found");
                    process::exit(1);
                }
            }
        }
        "add-device" => {
            if args.len() < 4 {
                eprintln!(
                    "Usage: {} add-device <devpath> <subsystem> [devname] [driver]",
                    args[0]
                );
                process::exit(1);
            }
            let dev = sigmaos_udevd::DeviceInfo {
                devpath: args[2].clone(),
                devname: args.get(4).cloned(),
                subsystem: args[3].clone(),
                driver: args.get(5).cloned(),
                attrs: HashMap::new(),
                mode: None,
                owner: None,
                group: None,
                symlinks: Vec::new(),
                run_programs: Vec::new(),
                first_seen: chrono::Utc::now(),
                last_seen: chrono::Utc::now(),
            };
            mgr.register_device(dev)?;
            mgr.save()?;
            println!("Device added");
        }
        "remove-device" => {
            if args.len() < 3 {
                eprintln!("Usage: {} remove-device <devpath>", args[0]);
                process::exit(1);
            }
            if mgr.remove_device(&args[2])? {
                mgr.save()?;
                println!("Device removed");
            } else {
                eprintln!("Device not found");
                process::exit(1);
            }
        }
        "event" => {
            if args.len() < 4 {
                eprintln!("Usage: {} event <devpath> <action>", args[0]);
                process::exit(1);
            }
            let Some(action) = parse_action(&args[3]) else {
                eprintln!(
                    "Unknown event action: {} (expected add|remove|change|unbind|bind|coldplug)",
                    args[3]
                );
                process::exit(1);
            };
            let applied = mgr.process_event(&args[2], action)?;
            mgr.save()?;
            println!("Matched rules: {}", applied.matched_rules.len());
            for r in applied.matched_rules {
                println!("  {}", r);
            }
        }
        "rules" => {
            for r in mgr.list_rules() {
                println!(
                    "{} [{}] pri={} enabled={}",
                    r.id, r.name, r.priority, r.enabled
                );
            }
        }
        "add-rule" => {
            if args.len() < 4 {
                eprintln!(
                    "Usage: {} add-rule <id> <name> [subsystem] [key=val]",
                    args[0]
                );
                process::exit(1);
            }
            let matcher = RuleMatch {
                subsystem: args.get(4).cloned(),
                attr: args.get(5).and_then(|s| {
                    let mut it = s.splitn(2, '=');
                    Some((it.next()?.to_string(), it.next()?.to_string()))
                }),
                ..Default::default()
            };
            let rule = UdevRule::new(args[2].clone(), args[3].clone(), matcher)?;
            mgr.add_rule(rule)?;
            mgr.save()?;
            println!("Rule added");
        }
        "remove-rule" => {
            if args.len() < 3 {
                eprintln!("Usage: {} remove-rule <id>", args[0]);
                process::exit(1);
            }
            if mgr.remove_rule(&args[2]) {
                mgr.save()?;
                println!("Rule removed");
            } else {
                eprintln!("Rule not found");
                process::exit(1);
            }
        }
        "start" => {
            mgr.start();
            mgr.save()?;
            println!("Daemon started");
        }
        "stop" => {
            mgr.stop();
            mgr.save()?;
            println!("Daemon stopped");
        }
        "path" => println!("{}", state_path().display()),
        _ => {
            eprintln!("Unknown command: {}", args[1]);
            process::exit(1);
        }
    }
    Ok(())
}
