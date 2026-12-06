---
title: jwt
description: JWT decoder, claim extractor, and timestamp humanizer.
---

`jwt` decodes and inspects JSON Web Tokens. It reads from an argument or
stdin (so `pbpaste | belt jwt` works on macOS), prints the header/payload/
signature individually, or extracts specific claims.

## Usage

```
belt-jwt [TOKEN] [OPTIONS]
```

Also available as `belt jwt`.

### Examples

```sh
belt jwt eyJhbGci...               # decode and display token info
pbpaste | belt jwt                 # read from clipboard via stdin (macOS)
xclip -o -sel clip | belt jwt      # ...or wl-paste | belt jwt (Linux)
belt jwt -p <TOKEN>                # output payload JSON only
belt jwt -c exp,sub,roles <TOKEN>  # extract specific claim values
```

## Options

| Flag                   | Meaning                                                |
| :--------------------- | :----------------------------------------------------- |
| `-p, --payload`        | Print payload JSON only.                              |
| `-H, --header`         | Print header JSON only.                               |
| `-s, --signature`      | Print signature only.                                 |
| `-c, --claims <KEYS>`  | Comma-separated list of claim names to extract.       |
| `-j, --json`           | Raw unformatted JSON (ideal for piping into jq).      |
| `--color`              | Force colour output.                                  |
| `--no-color`           | Disable colour output.                                |
| `-h, --help`           | Print help.                                           |
| `-V, --version`        | Print version.                                        |
