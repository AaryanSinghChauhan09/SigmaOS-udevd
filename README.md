# SigmaOS-udevd

Device event daemon for SigmaOS — manages device registry, udev-style rules, and event processing.

## Features

- **Device Registry**: Track devices by path with subsystem, driver, attributes
- **Event Model**: add/remove/change/bind/unbind/coldplug actions
- **Rule Engine**: Match on subsystem, kernel name, attributes, driver, action
- **Rule Actions**: Assign mode/owner/group, create symlinks, run programs
- **Priority Ordering**: Rules execute in priority order, later rules override
- **Event Log**: Bounded event history for debugging
- **JSON Persistence**: `$XDG_STATE_HOME/sigmaos/udevd.json`

## CLI

```
sigmaos-udevd devices [subsystem]
sigmaos-udevd get <devpath>
sigmaos-udevd add-device <devpath> <subsystem> [devname] [driver]
sigmaos-udevd remove-device <devpath>
sigmaos-udevd event <devpath> <action>
sigmaos-udevd rules
sigmaos-udevd add-rule <id> <name> [subsystem] [key=val]
sigmaos-udevd remove-rule <id>
sigmaos-udevd start | stop
sigmaos-udevd path
```

## Build & Test

```sh
cargo build
cargo test
```

## What's next

- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- [SigmaOS-system-monitor](https://github.com/AaryanSinghChauhan09/SigmaOS-system-monitor) — System monitor for SigmaOS
- [SigmaOS-hardware](https://github.com/AaryanSinghChauhan09/SigmaOS-hardware) — Hardware inventory — system summary, USB/PCI trees, battery health (lshw/lsusb/lspci).
