+++
title = "portkill"
description = "Sub-millisecond port inspector and process killer."
weight = 2

[extra]
icon = "icons/portkill.svg"
install = "brew install alanrsoares/tap/belt-portkill"
example = "belt portkill 3000 8080"
+++

`portkill` inspects listening ports and kills the processes that hold them.
It shells out to `lsof` and `kill` (macOS, Linux) or parses `netstat` output
(Windows).

## Usage

```text
belt-portkill [PORTS...] [OPTIONS]
```

Also available as `belt portkill`.

### Examples

```sh
belt portkill                # list all active listening ports
belt portkill 3000 8080      # kill processes listening on 3000 and 8080
belt portkill -f node        # kill processes by command name
belt portkill -l 3000        # list (filtered) without killing
belt portkill --dry-run 3000 # show what would be killed
```

## Sample output

```text
$ belt portkill
  PORT    PID     USER    COMMAND
  3000    41820   alan    bun (next-server)
  5432    1204    alan    postgres
  8080    42105   alan    cargo-watch

$ belt portkill 3000
✓ Killed PID 41820 (bun) on port 3000 via SIGTERM
```

## Options

| Flag             | Meaning                                            |
| :--------------- | :------------------------------------------------- |
| `-k, --kill`     | Explicitly kill matched processes.                 |
| `-l, --list`     | List matched listening sockets instead of killing. |
| `-f, --find <n>` | Match processes whose command contains `<n>`.      |
| `-9, --force`    | Use `SIGKILL` instead of `SIGTERM`.                |
| `--dry-run`      | Show what would be killed without sending signals. |
| `--color`        | Force colour output.                               |
| `--no-color`     | Disable colour output.                             |
| `-h, --help`     | Print help.                                        |
| `-V, --version`  | Print version.                                     |
