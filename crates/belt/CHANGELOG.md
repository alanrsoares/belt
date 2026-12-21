# Changelog

## [0.9.2](https://github.com/alanrsoares/belt/compare/belt-v0.9.1...belt-v0.9.2) (2026-12-21)

## [0.9.1](https://github.com/alanrsoares/belt/compare/belt-v0.9.0...belt-v0.9.1) (2026-12-13)

## [0.9.0](https://github.com/alanrsoares/belt/compare/belt-v0.8.1...belt-v0.9.0) (2026-12-13)


### Features

* **webdriver:** exact role names and hit note ([#91](https://github.com/alanrsoares/belt/issues/91)) ([4dfbe52](https://github.com/alanrsoares/belt/commit/4dfbe52880e889ec7f7ddf25cfd4a9008bb7468f))

## [0.8.1](https://github.com/alanrsoares/belt/compare/belt-v0.8.0...belt-v0.8.1) (2026-12-08)


### Bug Fixes

* **belt:** silence xattr in belt update ([#69](https://github.com/alanrsoares/belt/issues/69)) ([4e5b909](https://github.com/alanrsoares/belt/commit/4e5b90957d1a771294ce2005a66454b367594f6d))

## [0.8.0](https://github.com/alanrsoares/belt/compare/belt-v0.7.3...belt-v0.8.0) (2026-12-08)


### Features

* **fanout:** add package:false and dependsOn config ([#62](https://github.com/alanrsoares/belt/issues/62)) ([1b9a7aa](https://github.com/alanrsoares/belt/commit/1b9a7aaf6eac43c497792fe98262354fc017c0f5))

## [0.7.3](https://github.com/alanrsoares/belt/compare/belt-v0.7.2...belt-v0.7.3) (2026-12-08)


### Bug Fixes

* **belt:** pick the newest release, not the first ([#59](https://github.com/alanrsoares/belt/issues/59)) ([4b7d06a](https://github.com/alanrsoares/belt/commit/4b7d06a8db16be67ef04bec6dfc63845d02d8a02))

## [0.7.2](https://github.com/alanrsoares/belt/compare/belt-v0.7.1...belt-v0.7.2) (2026-12-07)

## [0.7.1](https://github.com/alanrsoares/belt/compare/belt-v0.7.0...belt-v0.7.1) (2026-12-07)


### Bug Fixes

* **belt:** retry ETXTBSY in local_version ([5aa9d97](https://github.com/alanrsoares/belt/commit/5aa9d97a432d2a9b4568d3e3559b092df222cc00))

## [0.7.0](https://github.com/alanrsoares/belt/compare/belt-v0.6.0...belt-v0.7.0) (2026-12-07)


### Features

* **docs:** migrate docs to zola and tighten perf ([#51](https://github.com/alanrsoares/belt/issues/51)) ([8db1ccf](https://github.com/alanrsoares/belt/commit/8db1ccfef684ea21f62f1b7e0317cd96b32d9177))

## [0.6.0](https://github.com/alanrsoares/belt/compare/belt-v0.5.0...belt-v0.6.0) (2026-12-06)


### Features

* **belt:** add self-upgrade update command ([df42433](https://github.com/alanrsoares/belt/commit/df4243347995eecc703809a0e7733fed1d07345d))


### Bug Fixes

* **belt:** address review findings on belt update ([1831ab1](https://github.com/alanrsoares/belt/commit/1831ab1e4c978f8c920e7915b6ed48e773aa4d02))

## [0.5.0](https://github.com/alanrsoares/belt/compare/belt-v0.4.1...belt-v0.5.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **repo:** belt now dispatches to belt-<tool> binaries instead of bare tool names.

### Features

* **repo:** prefix tool binaries with belt- ([#30](https://github.com/alanrsoares/belt/issues/30)) ([e59f8ef](https://github.com/alanrsoares/belt/commit/e59f8effd08308f300c67ec7f908ebca88aa3f0c))

## [0.4.1](https://github.com/alanrsoares/belt/compare/belt-v0.4.0...belt-v0.4.1) (2026-12-01)

## [0.4.0](https://github.com/alanrsoares/belt/compare/belt-v0.3.0...belt-v0.4.0) (2026-11-30)


### Features

* **belt:** add dispatcher and stdio MCP server ([939860a](https://github.com/alanrsoares/belt/commit/939860a6e46e043e1654e934573cea722d680aad))
* **belt:** add dispatcher and stdio MCP server ([6148774](https://github.com/alanrsoares/belt/commit/6148774769a644978aa5af6d7847d3b95a258b84))
* **belt:** add typed browser_* MCP tools ([#9](https://github.com/alanrsoares/belt/issues/9)) ([80ad584](https://github.com/alanrsoares/belt/commit/80ad58435035c999edfa65c05d778220ee187b89))
* **belt:** keep webdriver alive across MCP calls ([#8](https://github.com/alanrsoares/belt/issues/8)) ([a3cd2d9](https://github.com/alanrsoares/belt/commit/a3cd2d9593797c6a7a5ed2a1f3bbb828d66716de))
* **pr:** add terminal PR overview tool ([#10](https://github.com/alanrsoares/belt/issues/10)) ([720befe](https://github.com/alanrsoares/belt/commit/720befe7bbd177b761a56e78cb0146060924a282))


### Bug Fixes

* **belt:** cap MCP tool output at 1 MiB per stream ([1a838db](https://github.com/alanrsoares/belt/commit/1a838db78ee614263ecfc73ff935aca297aa3f06))
* **belt:** time out hung MCP tool calls ([01bd0a1](https://github.com/alanrsoares/belt/commit/01bd0a1b5963030c92a4addeb3294da726ec626f))
