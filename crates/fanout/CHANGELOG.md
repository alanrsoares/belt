# Changelog

## [0.12.0](https://github.com/alanrsoares/belt/compare/fanout-v0.11.0...fanout-v0.12.0) (2026-12-21)


### Features

* **fanout:** cache custom gates, add extra inputs ([db5d99a](https://github.com/alanrsoares/belt/commit/db5d99af7f2ade32cf03917f47fc4a45047eeda6)), refs [#122](https://github.com/alanrsoares/belt/issues/122)


### Bug Fixes

* **fanout:** reject targets that is not an object ([74c7f45](https://github.com/alanrsoares/belt/commit/74c7f45ae64795f971d05825b72292ac0ea6ebb6))

## [0.11.0](https://github.com/alanrsoares/belt/compare/fanout-v0.10.1...fanout-v0.11.0) (2026-12-13)


### Features

* **fanout:** cache passing check tasks ([#110](https://github.com/alanrsoares/belt/issues/110)) ([fd2c51f](https://github.com/alanrsoares/belt/commit/fd2c51f5bd3cf194e653cd1b8c39e307a198cf95))
* **fanout:** rank tasks by measured durations ([#108](https://github.com/alanrsoares/belt/issues/108)) ([f56f461](https://github.com/alanrsoares/belt/commit/f56f4614bc76ccc639116903044b4b5c27a43bdd))

## [0.10.1](https://github.com/alanrsoares/belt/compare/fanout-v0.10.0...fanout-v0.10.1) (2026-12-13)

## [0.10.0](https://github.com/alanrsoares/belt/compare/fanout-v0.9.0...fanout-v0.10.0) (2026-12-13)


### Features

* **webdriver:** exact role names and hit note ([#91](https://github.com/alanrsoares/belt/issues/91)) ([4dfbe52](https://github.com/alanrsoares/belt/commit/4dfbe52880e889ec7f7ddf25cfd4a9008bb7468f))

## [0.9.0](https://github.com/alanrsoares/belt/compare/fanout-v0.8.2...fanout-v0.9.0) (2026-12-08)


### Features

* **fanout:** add package:false and dependsOn config ([#62](https://github.com/alanrsoares/belt/issues/62)) ([1b9a7aa](https://github.com/alanrsoares/belt/commit/1b9a7aaf6eac43c497792fe98262354fc017c0f5))

## [0.8.2](https://github.com/alanrsoares/belt/compare/fanout-v0.8.1...fanout-v0.8.2) (2026-12-07)

## [0.8.1](https://github.com/alanrsoares/belt/compare/fanout-v0.8.0...fanout-v0.8.1) (2026-12-07)


### Performance Improvements

* **fanout:** cut per-line and --since overhead ([#53](https://github.com/alanrsoares/belt/issues/53)) ([697f5d5](https://github.com/alanrsoares/belt/commit/697f5d551e5957220935e6a5854de46a07c3b3bd))

## [0.8.0](https://github.com/alanrsoares/belt/compare/fanout-v0.7.0...fanout-v0.8.0) (2026-12-07)


### Features

* **docs:** add starlight docs site ([#50](https://github.com/alanrsoares/belt/issues/50)) ([a3666f3](https://github.com/alanrsoares/belt/commit/a3666f359b9fc8b7be986439111fb722628de21f))
* **docs:** migrate docs to zola and tighten perf ([#51](https://github.com/alanrsoares/belt/issues/51)) ([8db1ccf](https://github.com/alanrsoares/belt/commit/8db1ccfef684ea21f62f1b7e0317cd96b32d9177))

## [0.7.0](https://github.com/alanrsoares/belt/compare/fanout-v0.6.0...fanout-v0.7.0) (2026-12-04)


### Features

* **fanout:** add affected query and filter grammar ([#36](https://github.com/alanrsoares/belt/issues/36)) ([7230b68](https://github.com/alanrsoares/belt/commit/7230b68a55f26afe30c7f1e8c29589d8b0da3c30))


### Bug Fixes

* **repo:** use belt- names in tool help and version ([#34](https://github.com/alanrsoares/belt/issues/34)) ([eead2f6](https://github.com/alanrsoares/belt/commit/eead2f6fae0a7407191e83be2b980d2718d86336))

## [0.6.0](https://github.com/alanrsoares/belt/compare/fanout-v0.5.0...fanout-v0.6.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **repo:** belt now dispatches to belt-<tool> binaries instead of bare tool names.

### Features

* **fanout:** add per-task cost hint in fanout.json ([c6f5f28](https://github.com/alanrsoares/belt/commit/c6f5f2812a25a3ff41f7f41045745b7131e60e01)), closes [#3](https://github.com/alanrsoares/belt/issues/3)
* **fanout:** CI-parseable report and per-task cost hint ([abc6a94](https://github.com/alanrsoares/belt/commit/abc6a949b9453b7e93f3b7618387e4b8b9090e5a))
* **fanout:** polish live view and catch typos ([0e5548b](https://github.com/alanrsoares/belt/commit/0e5548bf4dd82380aed6e361ad23363b61202a9b))
* **fanout:** print CI-parseable report off a TTY ([8f62d5b](https://github.com/alanrsoares/belt/commit/8f62d5b0177fede94d61b8ccdf1ed56817a1a971)), closes [#3](https://github.com/alanrsoares/belt/issues/3)
* **pr:** add terminal PR overview tool ([#10](https://github.com/alanrsoares/belt/issues/10)) ([720befe](https://github.com/alanrsoares/belt/commit/720befe7bbd177b761a56e78cb0146060924a282))
* **repo:** prefix tool binaries with belt- ([#30](https://github.com/alanrsoares/belt/issues/30)) ([e59f8ef](https://github.com/alanrsoares/belt/commit/e59f8effd08308f300c67ec7f908ebca88aa3f0c))


### Bug Fixes

* **fanout:** close task stdin and stop waiting on leaked pipes ([#20](https://github.com/alanrsoares/belt/issues/20)) ([973f882](https://github.com/alanrsoares/belt/commit/973f88234a0bc011e4cc3364a51b274583c4ff1f))
* **fanout:** fail a task whose runner panics ([#23](https://github.com/alanrsoares/belt/issues/23)) ([4caf373](https://github.com/alanrsoares/belt/commit/4caf373e8c07c8c3a9f97c0a968c034b7e257863))
* **fanout:** fix worker race and topological DAG ([ee11f90](https://github.com/alanrsoares/belt/commit/ee11f90bbd04c4154ce2433c83eeaea982a520bf))
* **fanout:** stop running tasks on SIGINT, SIGTERM and SIGHUP ([#21](https://github.com/alanrsoares/belt/issues/21)) ([25a9527](https://github.com/alanrsoares/belt/commit/25a9527b1a07f02036c2e915fbddc3c54ab7b3c0))


### Performance Improvements

* **fanout:** speed up scheduling and output ([7af1cfd](https://github.com/alanrsoares/belt/commit/7af1cfd3f9e1b38772e3f9faa713426b3c35088b))
* **fanout:** speed up scheduling and output ([2f721fb](https://github.com/alanrsoares/belt/commit/2f721fb657a6812eb54800b23c6b6fe3b12800c6))

## [0.5.0](https://github.com/alanrsoares/belt/compare/fanout-v0.4.1...fanout-v0.5.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **repo:** belt now dispatches to belt-<tool> binaries instead of bare tool names.

### Features

* **repo:** prefix tool binaries with belt- ([#30](https://github.com/alanrsoares/belt/issues/30)) ([e59f8ef](https://github.com/alanrsoares/belt/commit/e59f8effd08308f300c67ec7f908ebca88aa3f0c))

## [0.4.1](https://github.com/alanrsoares/belt/compare/fanout-v0.4.0...fanout-v0.4.1) (2026-12-01)


### Bug Fixes

* **fanout:** close task stdin and stop waiting on leaked pipes ([#20](https://github.com/alanrsoares/belt/issues/20)) ([973f882](https://github.com/alanrsoares/belt/commit/973f88234a0bc011e4cc3364a51b274583c4ff1f))
* **fanout:** fail a task whose runner panics ([#23](https://github.com/alanrsoares/belt/issues/23)) ([4caf373](https://github.com/alanrsoares/belt/commit/4caf373e8c07c8c3a9f97c0a968c034b7e257863))
* **fanout:** stop running tasks on SIGINT, SIGTERM and SIGHUP ([#21](https://github.com/alanrsoares/belt/issues/21)) ([25a9527](https://github.com/alanrsoares/belt/commit/25a9527b1a07f02036c2e915fbddc3c54ab7b3c0))

## [0.4.0](https://github.com/alanrsoares/belt/compare/fanout-v0.3.0...fanout-v0.4.0) (2026-11-30)


### Features

* **fanout:** add per-task cost hint in fanout.json ([c6f5f28](https://github.com/alanrsoares/belt/commit/c6f5f2812a25a3ff41f7f41045745b7131e60e01)), closes [#3](https://github.com/alanrsoares/belt/issues/3)
* **fanout:** CI-parseable report and per-task cost hint ([abc6a94](https://github.com/alanrsoares/belt/commit/abc6a949b9453b7e93f3b7618387e4b8b9090e5a))
* **fanout:** polish live view and catch typos ([0e5548b](https://github.com/alanrsoares/belt/commit/0e5548bf4dd82380aed6e361ad23363b61202a9b))
* **fanout:** print CI-parseable report off a TTY ([8f62d5b](https://github.com/alanrsoares/belt/commit/8f62d5b0177fede94d61b8ccdf1ed56817a1a971)), closes [#3](https://github.com/alanrsoares/belt/issues/3)
* **pr:** add terminal PR overview tool ([#10](https://github.com/alanrsoares/belt/issues/10)) ([720befe](https://github.com/alanrsoares/belt/commit/720befe7bbd177b761a56e78cb0146060924a282))


### Bug Fixes

* **fanout:** fix worker race and topological DAG ([ee11f90](https://github.com/alanrsoares/belt/commit/ee11f90bbd04c4154ce2433c83eeaea982a520bf))


### Performance Improvements

* **fanout:** speed up scheduling and output ([7af1cfd](https://github.com/alanrsoares/belt/commit/7af1cfd3f9e1b38772e3f9faa713426b3c35088b))
* **fanout:** speed up scheduling and output ([2f721fb](https://github.com/alanrsoares/belt/commit/2f721fb657a6812eb54800b23c6b6fe3b12800c6))
