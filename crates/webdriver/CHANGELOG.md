# Changelog

## [0.8.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.7.0...webdriver-v0.8.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **repo:** belt now dispatches to belt-<tool> binaries instead of bare tool names.

### Features

* **belt:** keep webdriver alive across MCP calls ([#8](https://github.com/alanrsoares/belt/issues/8)) ([a3cd2d9](https://github.com/alanrsoares/belt/commit/a3cd2d9593797c6a7a5ed2a1f3bbb828d66716de))
* **repo:** prefix tool binaries with belt- ([#30](https://github.com/alanrsoares/belt/issues/30)) ([e59f8ef](https://github.com/alanrsoares/belt/commit/e59f8effd08308f300c67ec7f908ebca88aa3f0c))
* **webdriver:** add &gt;&gt; scoping, fill-env and repl stop ([#17](https://github.com/alanrsoares/belt/issues/17)) ([0ad4565](https://github.com/alanrsoares/belt/commit/0ad4565c1a20f4dd865d8d7577fd59290f2f6843))
* **webdriver:** add if/unless, record speed and a redirect warning ([#12](https://github.com/alanrsoares/belt/issues/12)) ([d2adf02](https://github.com/alanrsoares/belt/commit/d2adf0228d468f7ef23152384603761336bbf89d))
* **webdriver:** add record, caption and upload verbs ([#11](https://github.com/alanrsoares/belt/issues/11)) ([41b0ecf](https://github.com/alanrsoares/belt/commit/41b0ecf853404f7aa62c485f61fa6ec996ae2670))
* **webdriver:** narrate recordings, export captions ([#26](https://github.com/alanrsoares/belt/issues/26)) ([5504e78](https://github.com/alanrsoares/belt/commit/5504e7879914fcaebfee7c8ca7b1a8a37b2aa601))
* **webdriver:** ship agent skill in repo ([dbe9159](https://github.com/alanrsoares/belt/commit/dbe91593683a91c4179f16e558c397fad1b13ced)), closes [#5](https://github.com/alanrsoares/belt/issues/5)
* **webdriver:** templates and multi-path upload ([#24](https://github.com/alanrsoares/belt/issues/24)) ([c209b90](https://github.com/alanrsoares/belt/commit/c209b90752b8e9df1cff64f7eb789fc9208f76e3))


### Bug Fixes

* **webdriver:** harden CDP framing and keep-going ([4db6894](https://github.com/alanrsoares/belt/commit/4db6894f30d5820004ef3e7c08eda326f3a2a874))
* **webdriver:** prefer a visible locator match ([#28](https://github.com/alanrsoares/belt/issues/28)) ([c408234](https://github.com/alanrsoares/belt/commit/c408234bd7387ec75c35cd500bedf9652f60934e))
* **webdriver:** tighten DSL parsing and tokenizer ([#14](https://github.com/alanrsoares/belt/issues/14)) ([0d339f5](https://github.com/alanrsoares/belt/commit/0d339f5229e66b85df287b23c535ec7bdbc22ce5))

## [0.7.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.6.0...webdriver-v0.7.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **repo:** belt now dispatches to belt-<tool> binaries instead of bare tool names.

### Features

* **belt:** keep webdriver alive across MCP calls ([#8](https://github.com/alanrsoares/belt/issues/8)) ([a3cd2d9](https://github.com/alanrsoares/belt/commit/a3cd2d9593797c6a7a5ed2a1f3bbb828d66716de))
* **repo:** prefix tool binaries with belt- ([#30](https://github.com/alanrsoares/belt/issues/30)) ([e59f8ef](https://github.com/alanrsoares/belt/commit/e59f8effd08308f300c67ec7f908ebca88aa3f0c))
* **webdriver:** add &gt;&gt; scoping, fill-env and repl stop ([#17](https://github.com/alanrsoares/belt/issues/17)) ([0ad4565](https://github.com/alanrsoares/belt/commit/0ad4565c1a20f4dd865d8d7577fd59290f2f6843))
* **webdriver:** add if/unless, record speed and a redirect warning ([#12](https://github.com/alanrsoares/belt/issues/12)) ([d2adf02](https://github.com/alanrsoares/belt/commit/d2adf0228d468f7ef23152384603761336bbf89d))
* **webdriver:** add record, caption and upload verbs ([#11](https://github.com/alanrsoares/belt/issues/11)) ([41b0ecf](https://github.com/alanrsoares/belt/commit/41b0ecf853404f7aa62c485f61fa6ec996ae2670))
* **webdriver:** narrate recordings, export captions ([#26](https://github.com/alanrsoares/belt/issues/26)) ([5504e78](https://github.com/alanrsoares/belt/commit/5504e7879914fcaebfee7c8ca7b1a8a37b2aa601))
* **webdriver:** ship agent skill in repo ([dbe9159](https://github.com/alanrsoares/belt/commit/dbe91593683a91c4179f16e558c397fad1b13ced)), closes [#5](https://github.com/alanrsoares/belt/issues/5)
* **webdriver:** templates and multi-path upload ([#24](https://github.com/alanrsoares/belt/issues/24)) ([c209b90](https://github.com/alanrsoares/belt/commit/c209b90752b8e9df1cff64f7eb789fc9208f76e3))


### Bug Fixes

* **webdriver:** harden CDP framing and keep-going ([4db6894](https://github.com/alanrsoares/belt/commit/4db6894f30d5820004ef3e7c08eda326f3a2a874))
* **webdriver:** prefer a visible locator match ([#28](https://github.com/alanrsoares/belt/issues/28)) ([c408234](https://github.com/alanrsoares/belt/commit/c408234bd7387ec75c35cd500bedf9652f60934e))
* **webdriver:** tighten DSL parsing and tokenizer ([#14](https://github.com/alanrsoares/belt/issues/14)) ([0d339f5](https://github.com/alanrsoares/belt/commit/0d339f5229e66b85df287b23c535ec7bdbc22ce5))

## [0.6.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.5.1...webdriver-v0.6.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **repo:** belt now dispatches to belt-<tool> binaries instead of bare tool names.

### Features

* **repo:** prefix tool binaries with belt- ([#30](https://github.com/alanrsoares/belt/issues/30)) ([e59f8ef](https://github.com/alanrsoares/belt/commit/e59f8effd08308f300c67ec7f908ebca88aa3f0c))

## [0.5.1](https://github.com/alanrsoares/belt/compare/webdriver-v0.5.0...webdriver-v0.5.1) (2026-12-03)


### Bug Fixes

* **webdriver:** prefer a visible locator match ([#28](https://github.com/alanrsoares/belt/issues/28)) ([c408234](https://github.com/alanrsoares/belt/commit/c408234bd7387ec75c35cd500bedf9652f60934e))

## [0.5.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.4.1...webdriver-v0.5.0) (2026-12-03)


### Features

* **webdriver:** narrate recordings, export captions ([#26](https://github.com/alanrsoares/belt/issues/26)) ([5504e78](https://github.com/alanrsoares/belt/commit/5504e7879914fcaebfee7c8ca7b1a8a37b2aa601))
* **webdriver:** templates and multi-path upload ([#24](https://github.com/alanrsoares/belt/issues/24)) ([c209b90](https://github.com/alanrsoares/belt/commit/c209b90752b8e9df1cff64f7eb789fc9208f76e3))

## [0.4.1](https://github.com/alanrsoares/belt/compare/webdriver-v0.4.0...webdriver-v0.4.1) (2026-12-01)

## [0.4.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.3.0...webdriver-v0.4.0) (2026-11-30)


### Features

* **belt:** keep webdriver alive across MCP calls ([#8](https://github.com/alanrsoares/belt/issues/8)) ([a3cd2d9](https://github.com/alanrsoares/belt/commit/a3cd2d9593797c6a7a5ed2a1f3bbb828d66716de))
* **webdriver:** add &gt;&gt; scoping, fill-env and repl stop ([#17](https://github.com/alanrsoares/belt/issues/17)) ([0ad4565](https://github.com/alanrsoares/belt/commit/0ad4565c1a20f4dd865d8d7577fd59290f2f6843))
* **webdriver:** add if/unless, record speed and a redirect warning ([#12](https://github.com/alanrsoares/belt/issues/12)) ([d2adf02](https://github.com/alanrsoares/belt/commit/d2adf0228d468f7ef23152384603761336bbf89d))
* **webdriver:** add record, caption and upload verbs ([#11](https://github.com/alanrsoares/belt/issues/11)) ([41b0ecf](https://github.com/alanrsoares/belt/commit/41b0ecf853404f7aa62c485f61fa6ec996ae2670))
* **webdriver:** ship agent skill in repo ([dbe9159](https://github.com/alanrsoares/belt/commit/dbe91593683a91c4179f16e558c397fad1b13ced)), closes [#5](https://github.com/alanrsoares/belt/issues/5)


### Bug Fixes

* **webdriver:** harden CDP framing and keep-going ([4db6894](https://github.com/alanrsoares/belt/commit/4db6894f30d5820004ef3e7c08eda326f3a2a874))
* **webdriver:** tighten DSL parsing and tokenizer ([#14](https://github.com/alanrsoares/belt/issues/14)) ([0d339f5](https://github.com/alanrsoares/belt/commit/0d339f5229e66b85df287b23c535ec7bdbc22ce5))
