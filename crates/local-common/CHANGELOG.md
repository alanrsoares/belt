# Changelog

## [0.8.2](https://github.com/alanrsoares/belt/compare/local-common-v0.8.1...local-common-v0.8.2) (2026-12-21)


### Bug Fixes

* **webdriver:** close the browser on a signal ([7ce146e](https://github.com/alanrsoares/belt/commit/7ce146eb848af3ec13e9cffff4aad18bdc0b338e)), refs [#121](https://github.com/alanrsoares/belt/issues/121)
* **webdriver:** end browser helpers before cleanup ([b0da336](https://github.com/alanrsoares/belt/commit/b0da3367245d2d0e4483201f55303b5b02e80b7e))

## [0.8.1](https://github.com/alanrsoares/belt/compare/local-common-v0.8.0...local-common-v0.8.1) (2026-12-13)


### Bug Fixes

* **local-common:** parse JSON strictly per RFC 8259 ([#95](https://github.com/alanrsoares/belt/issues/95)) ([d75cbda](https://github.com/alanrsoares/belt/commit/d75cbda8730d360b18f370d48b3b7f2ecb199f42))

## [0.8.0](https://github.com/alanrsoares/belt/compare/local-common-v0.7.0...local-common-v0.8.0) (2026-12-13)


### Features

* **webdriver:** exact role names and hit note ([#91](https://github.com/alanrsoares/belt/issues/91)) ([4dfbe52](https://github.com/alanrsoares/belt/commit/4dfbe52880e889ec7f7ddf25cfd4a9008bb7468f))

## [0.7.0](https://github.com/alanrsoares/belt/compare/local-common-v0.6.0...local-common-v0.7.0) (2026-12-08)


### Features

* **fanout:** add package:false and dependsOn config ([#62](https://github.com/alanrsoares/belt/issues/62)) ([1b9a7aa](https://github.com/alanrsoares/belt/commit/1b9a7aaf6eac43c497792fe98262354fc017c0f5))

## [0.6.0](https://github.com/alanrsoares/belt/compare/local-common-v0.5.0...local-common-v0.6.0) (2026-12-07)


### Features

* **webdriver:** add QA verbs, dry-run and --say ([#56](https://github.com/alanrsoares/belt/issues/56)) ([9123762](https://github.com/alanrsoares/belt/commit/9123762c6220dbaf6a39b57ab1be4c1036710379))


### Bug Fixes

* **local-common:** keep kill errors off stderr ([9123762](https://github.com/alanrsoares/belt/commit/9123762c6220dbaf6a39b57ab1be4c1036710379))
* **webdriver:** show a card scene's title across a goto ([9123762](https://github.com/alanrsoares/belt/commit/9123762c6220dbaf6a39b57ab1be4c1036710379))

## [0.5.0](https://github.com/alanrsoares/belt/compare/local-common-v0.4.1...local-common-v0.5.0) (2026-12-07)


### Features

* **docs:** add starlight docs site ([#50](https://github.com/alanrsoares/belt/issues/50)) ([a3666f3](https://github.com/alanrsoares/belt/commit/a3666f359b9fc8b7be986439111fb722628de21f))
* **docs:** migrate docs to zola and tighten perf ([#51](https://github.com/alanrsoares/belt/issues/51)) ([8db1ccf](https://github.com/alanrsoares/belt/commit/8db1ccfef684ea21f62f1b7e0317cd96b32d9177))


### Bug Fixes

* **local-common:** advance past multibyte chars in strings ([b433a82](https://github.com/alanrsoares/belt/commit/b433a824acc07117229480aa16b8a1bd202d1436))


### Performance Improvements

* **local-common:** decode base64 in one table-driven pass ([d274c0d](https://github.com/alanrsoares/belt/commit/d274c0da3b665b0708c40c0e39f94af4ffa5fb35))
* **local-common:** parse JSON over bytes, not Vec&lt;char&gt; ([bd6c380](https://github.com/alanrsoares/belt/commit/bd6c38072dbb18026859be8c34dc441c3c1872a7))

## [0.4.1](https://github.com/alanrsoares/belt/compare/local-common-v0.4.0...local-common-v0.4.1) (2026-12-01)


### Bug Fixes

* **fanout:** stop running tasks on SIGINT, SIGTERM and SIGHUP ([#21](https://github.com/alanrsoares/belt/issues/21)) ([25a9527](https://github.com/alanrsoares/belt/commit/25a9527b1a07f02036c2e915fbddc3c54ab7b3c0))

## [0.4.0](https://github.com/alanrsoares/belt/compare/local-common-v0.3.0...local-common-v0.4.0) (2026-11-30)


### Features

* **fanout:** CI-parseable report and per-task cost hint ([abc6a94](https://github.com/alanrsoares/belt/commit/abc6a949b9453b7e93f3b7618387e4b8b9090e5a))
* **fanout:** polish live view and catch typos ([0e5548b](https://github.com/alanrsoares/belt/commit/0e5548bf4dd82380aed6e361ad23363b61202a9b))
* **pr:** add terminal PR overview tool ([#10](https://github.com/alanrsoares/belt/issues/10)) ([720befe](https://github.com/alanrsoares/belt/commit/720befe7bbd177b761a56e78cb0146060924a282))


### Bug Fixes

* **local-common:** make file_uri tests path-agnostic ([e354405](https://github.com/alanrsoares/belt/commit/e3544059c281e090ce1c74c7df71b4b0f2cee957))
* **local-common:** unify json/base64 and process ([d139a92](https://github.com/alanrsoares/belt/commit/d139a92f551ed235aa5a356a1b11c38d996f60ee))


### Performance Improvements

* **fanout:** speed up scheduling and output ([7af1cfd](https://github.com/alanrsoares/belt/commit/7af1cfd3f9e1b38772e3f9faa713426b3c35088b))
* **fanout:** speed up scheduling and output ([2f721fb](https://github.com/alanrsoares/belt/commit/2f721fb657a6812eb54800b23c6b6fe3b12800c6))
