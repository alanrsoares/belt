# Changelog

## [0.9.2](https://github.com/alanrsoares/belt/compare/portkill-v0.9.1...portkill-v0.9.2) (2026-12-21)

## [0.9.1](https://github.com/alanrsoares/belt/compare/portkill-v0.9.0...portkill-v0.9.1) (2026-12-13)

## [0.9.0](https://github.com/alanrsoares/belt/compare/portkill-v0.8.0...portkill-v0.9.0) (2026-12-13)


### Features

* **webdriver:** exact role names and hit note ([#91](https://github.com/alanrsoares/belt/issues/91)) ([4dfbe52](https://github.com/alanrsoares/belt/commit/4dfbe52880e889ec7f7ddf25cfd4a9008bb7468f))

## [0.8.0](https://github.com/alanrsoares/belt/compare/portkill-v0.7.1...portkill-v0.8.0) (2026-12-08)


### Features

* **fanout:** add package:false and dependsOn config ([#62](https://github.com/alanrsoares/belt/issues/62)) ([1b9a7aa](https://github.com/alanrsoares/belt/commit/1b9a7aaf6eac43c497792fe98262354fc017c0f5))

## [0.7.1](https://github.com/alanrsoares/belt/compare/portkill-v0.7.0...portkill-v0.7.1) (2026-12-07)

## [0.7.0](https://github.com/alanrsoares/belt/compare/portkill-v0.6.1...portkill-v0.7.0) (2026-12-07)


### Features

* **docs:** add starlight docs site ([#50](https://github.com/alanrsoares/belt/issues/50)) ([a3666f3](https://github.com/alanrsoares/belt/commit/a3666f359b9fc8b7be986439111fb722628de21f))
* **docs:** migrate docs to zola and tighten perf ([#51](https://github.com/alanrsoares/belt/issues/51)) ([8db1ccf](https://github.com/alanrsoares/belt/commit/8db1ccfef684ea21f62f1b7e0317cd96b32d9177))

## [0.6.1](https://github.com/alanrsoares/belt/compare/portkill-v0.6.0...portkill-v0.6.1) (2026-12-04)


### Bug Fixes

* **repo:** use belt- names in tool help and version ([#34](https://github.com/alanrsoares/belt/issues/34)) ([eead2f6](https://github.com/alanrsoares/belt/commit/eead2f6fae0a7407191e83be2b980d2718d86336))

## [0.6.0](https://github.com/alanrsoares/belt/compare/portkill-v0.5.0...portkill-v0.6.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **repo:** belt now dispatches to belt-<tool> binaries instead of bare tool names.

### Features

* **fanout:** CI-parseable report and per-task cost hint ([abc6a94](https://github.com/alanrsoares/belt/commit/abc6a949b9453b7e93f3b7618387e4b8b9090e5a))
* **repo:** prefix tool binaries with belt- ([#30](https://github.com/alanrsoares/belt/issues/30)) ([e59f8ef](https://github.com/alanrsoares/belt/commit/e59f8effd08308f300c67ec7f908ebca88aa3f0c))


### Bug Fixes

* **portkill:** gate lsof query and kill to non-Windows ([4c26435](https://github.com/alanrsoares/belt/commit/4c26435e5e648222db2b4e791047a1de4830bb41))
* **portkill:** guard pid/port 0 and align table ([4fa377d](https://github.com/alanrsoares/belt/commit/4fa377d02591cda2423fd9f57c7a7d2fa56ee6c8))

## [0.5.0](https://github.com/alanrsoares/belt/compare/portkill-v0.4.1...portkill-v0.5.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **repo:** belt now dispatches to belt-<tool> binaries instead of bare tool names.

### Features

* **repo:** prefix tool binaries with belt- ([#30](https://github.com/alanrsoares/belt/issues/30)) ([e59f8ef](https://github.com/alanrsoares/belt/commit/e59f8effd08308f300c67ec7f908ebca88aa3f0c))

## [0.4.1](https://github.com/alanrsoares/belt/compare/portkill-v0.4.0...portkill-v0.4.1) (2026-12-01)

## [0.4.0](https://github.com/alanrsoares/belt/compare/portkill-v0.3.0...portkill-v0.4.0) (2026-11-30)


### Features

* **fanout:** CI-parseable report and per-task cost hint ([abc6a94](https://github.com/alanrsoares/belt/commit/abc6a949b9453b7e93f3b7618387e4b8b9090e5a))


### Bug Fixes

* **portkill:** gate lsof query and kill to non-Windows ([4c26435](https://github.com/alanrsoares/belt/commit/4c26435e5e648222db2b4e791047a1de4830bb41))
* **portkill:** guard pid/port 0 and align table ([4fa377d](https://github.com/alanrsoares/belt/commit/4fa377d02591cda2423fd9f57c7a7d2fa56ee6c8))
