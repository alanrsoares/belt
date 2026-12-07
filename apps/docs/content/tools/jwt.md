+++
title = "jwt"
description = "JWT decoder, claim extractor, and timestamp humanizer."
weight = 3

[extra]
icon = "icons/jwt.svg"
install = "brew install alanrsoares/tap/belt-jwt"
example = "pbpaste | belt jwt"
+++

`jwt` decodes and inspects JSON Web Tokens. It reads from an argument or
stdin (so `pbpaste | belt jwt` works on macOS), prints the header/payload/
signature individually, or extracts specific claims.

## Usage

```text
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

## Sample output

```text
$ pbpaste | belt jwt
● VALID (expires in 48m, epoch 1733534400)

HEADER
{
  "alg": "RS256",
  "kid": "key-2026-01",
  "typ": "JWT"
}

PAYLOAD
{
  "sub": "usr_01J9K7P2M8",
  "iss": "https://auth.example.com",
  "iat": 1733530800,
  "exp": 1733534400
}

SIGNATURE
SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c
```

## Options

| Flag                  | Meaning                                          |
| :-------------------- | :----------------------------------------------- |
| `-p, --payload`       | Print payload JSON only.                         |
| `-H, --header`        | Print header JSON only.                          |
| `-s, --signature`     | Print signature only.                            |
| `-c, --claims <KEYS>` | Comma-separated list of claim names to extract.  |
| `-j, --json`          | Raw unformatted JSON (ideal for piping into jq). |
| `--color`             | Force colour output.                             |
| `--no-color`          | Disable colour output.                           |
| `-h, --help`          | Print help.                                      |
| `-V, --version`       | Print version.                                   |
