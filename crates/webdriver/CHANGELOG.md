# Changelog

## [0.21.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.20.0...webdriver-v0.21.0) (2026-12-26)


### Features

* **webdriver:** put pictures on one sheet ([#131](https://github.com/alanrsoares/belt/issues/131)) ([c2df95b](https://github.com/alanrsoares/belt/commit/c2df95b5899e1b6e8def4accc53d614d607ec5aa))

## [0.20.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.19.3...webdriver-v0.20.0) (2026-12-26)


### Features

* **webdriver:** give viewport a pixel ratio ([#128](https://github.com/alanrsoares/belt/issues/128)) ([9f48f5e](https://github.com/alanrsoares/belt/commit/9f48f5e676c3940c2fc5323b1091b7abf33b743b))

## [0.19.3](https://github.com/alanrsoares/belt/compare/webdriver-v0.19.2...webdriver-v0.19.3) (2026-12-23)


### Bug Fixes

* **webdriver:** let a step answer for its verb ([#125](https://github.com/alanrsoares/belt/issues/125)) ([a36e5c7](https://github.com/alanrsoares/belt/commit/a36e5c79a77f4daec701a246f979f8fcc0aa3738))
* **webdriver:** stop losing recordings at run end ([#126](https://github.com/alanrsoares/belt/issues/126)) ([89c097e](https://github.com/alanrsoares/belt/commit/89c097e86e96929bc921895fa3fb202744d5e5e5))

## [0.19.2](https://github.com/alanrsoares/belt/compare/webdriver-v0.19.1...webdriver-v0.19.2) (2026-12-21)


### Bug Fixes

* **webdriver:** close the browser on a signal ([7ce146e](https://github.com/alanrsoares/belt/commit/7ce146eb848af3ec13e9cffff4aad18bdc0b338e)), refs [#121](https://github.com/alanrsoares/belt/issues/121)
* **webdriver:** compare viewport to the real size ([fe90762](https://github.com/alanrsoares/belt/commit/fe90762d1086637c19925a2f994919b94236c672))
* **webdriver:** end browser helpers before cleanup ([b0da336](https://github.com/alanrsoares/belt/commit/b0da3367245d2d0e4483201f55303b5b02e80b7e))
* **webdriver:** refuse a new viewport while recording ([c6db18c](https://github.com/alanrsoares/belt/commit/c6db18cdcc10fb986bcff3b4dc3ca12c29edfa83)), refs [#120](https://github.com/alanrsoares/belt/issues/120)

## [0.19.1](https://github.com/alanrsoares/belt/compare/webdriver-v0.19.0...webdriver-v0.19.1) (2026-12-14)


### Bug Fixes

* **webdriver:** act on the first enabled match ([#117](https://github.com/alanrsoares/belt/issues/117)) ([345956e](https://github.com/alanrsoares/belt/commit/345956ea0d2a9d39c7694656d3cb377bcf999967))
* **webdriver:** await a Promise that eval returns ([#118](https://github.com/alanrsoares/belt/issues/118)) ([8086c16](https://github.com/alanrsoares/belt/commit/8086c1681e2fb9a1f97ecfa11aca75ce3733af8c)), closes [#116](https://github.com/alanrsoares/belt/issues/116)

## [0.19.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.18.0...webdriver-v0.19.0) (2026-12-14)


### Features

* **webdriver:** close REPL gaps from [#111](https://github.com/alanrsoares/belt/issues/111) ([#112](https://github.com/alanrsoares/belt/issues/112)) ([46c8574](https://github.com/alanrsoares/belt/commit/46c8574c4153cc1a9fa7e1889997455e67c867d4))

## [0.18.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.17.0...webdriver-v0.18.0) (2026-12-13)


### ⚠ BREAKING CHANGES

* **webdriver:** YAPPR_URL is no longer read; set ELEVENLABS_URL.

### Bug Fixes

* **webdriver:** fail goto when the page never loads ([#105](https://github.com/alanrsoares/belt/issues/105)) ([ece7625](https://github.com/alanrsoares/belt/commit/ece7625ea77f58f7a9ccaf57afe45b5a992c3e5d))
* **webdriver:** read ELEVENLABS_URL for yappr ([#103](https://github.com/alanrsoares/belt/issues/103)) ([c5c7c8c](https://github.com/alanrsoares/belt/commit/c5c7c8c39953a19228a13f8c780d19b95c819e8c))

## [0.17.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.16.0...webdriver-v0.17.0) (2026-12-13)


### Features

* **webdriver:** add --deny-private and --idle-timeout ([#98](https://github.com/alanrsoares/belt/issues/98)) ([d9c0820](https://github.com/alanrsoares/belt/commit/d9c0820f863e7a269fd2fbd6ef94dc7f53d3e029))
* **webdriver:** add cookie, header and init-script verbs ([#97](https://github.com/alanrsoares/belt/issues/97)) ([2f71f36](https://github.com/alanrsoares/belt/commit/2f71f367b65669274f4be293fad8854782928714))
* **webdriver:** add markdown verb ([#99](https://github.com/alanrsoares/belt/issues/99)) ([88ff495](https://github.com/alanrsoares/belt/commit/88ff495d0e3b86d46ba41b5a25ea738caa58f6ed))
* **webdriver:** attach to a running browser with --cdp ([#100](https://github.com/alanrsoares/belt/issues/100)) ([459f050](https://github.com/alanrsoares/belt/commit/459f05049af84b97049fcb1f3ab88c531efe3fe9))


### Bug Fixes

* **webdriver:** break the ws client after a mid-frame failure ([#102](https://github.com/alanrsoares/belt/issues/102)) ([d063bb8](https://github.com/alanrsoares/belt/commit/d063bb8914525b81d22582a2c3cc2cf3ee8d76b6))
* **webdriver:** harden the WebSocket client per RFC 6455 ([#96](https://github.com/alanrsoares/belt/issues/96)) ([4eb5075](https://github.com/alanrsoares/belt/commit/4eb50751804d91b2005a13a847d1227cb6077af1))

## [0.16.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.15.0...webdriver-v0.16.0) (2026-12-13)


### Features

* **webdriver:** exact role names and hit note ([#91](https://github.com/alanrsoares/belt/issues/91)) ([4dfbe52](https://github.com/alanrsoares/belt/commit/4dfbe52880e889ec7f7ddf25cfd4a9008bb7468f))
* **webdriver:** json output and session pruning ([#93](https://github.com/alanrsoares/belt/issues/93)) ([c83c8c3](https://github.com/alanrsoares/belt/commit/c83c8c3ef63806db0caf27fbd769b9dd53ee7f31)), closes [#77](https://github.com/alanrsoares/belt/issues/77) [#85](https://github.com/alanrsoares/belt/issues/85) [#86](https://github.com/alanrsoares/belt/issues/86)

## [0.15.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.14.0...webdriver-v0.15.0) (2026-12-11)


### Features

* **bench:** compare webdriver, belt mcp, claude in chrome ([#82](https://github.com/alanrsoares/belt/issues/82)) ([7e893e7](https://github.com/alanrsoares/belt/commit/7e893e78eca787d4dcc1381364d990a20ce72417))

## [0.14.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.13.0...webdriver-v0.14.0) (2026-12-09)


### Features

* **webdriver:** add include for reusable scripts ([#80](https://github.com/alanrsoares/belt/issues/80)) ([e646575](https://github.com/alanrsoares/belt/commit/e646575ebb2b8c2bc916c28752a18c7a2f003e88)), closes [#76](https://github.com/alanrsoares/belt/issues/76)


### Bug Fixes

* **webdriver:** allow eval redeclare, hint same role ([#75](https://github.com/alanrsoares/belt/issues/75)) ([290fafd](https://github.com/alanrsoares/belt/commit/290fafdd767ecf063e93291fe518ba4c5de791bc)), closes [#72](https://github.com/alanrsoares/belt/issues/72) [#73](https://github.com/alanrsoares/belt/issues/73) [#74](https://github.com/alanrsoares/belt/issues/74)

## [0.13.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.12.0...webdriver-v0.13.0) (2026-12-08)


### Features

* **webdriver:** add tabs, mocks, HAR and music ([#65](https://github.com/alanrsoares/belt/issues/65)) ([38188b5](https://github.com/alanrsoares/belt/commit/38188b539b6699c9f03c0b1edad3809b964f4259))

## [0.12.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.11.0...webdriver-v0.12.0) (2026-12-08)


### Features

* **fanout:** add package:false and dependsOn config ([#62](https://github.com/alanrsoares/belt/issues/62)) ([1b9a7aa](https://github.com/alanrsoares/belt/commit/1b9a7aaf6eac43c497792fe98262354fc017c0f5))

## [0.11.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.10.0...webdriver-v0.11.0) (2026-12-08)


### Features

* **webdriver:** add --plan to preview takes ([#61](https://github.com/alanrsoares/belt/issues/61)) ([9f290c9](https://github.com/alanrsoares/belt/commit/9f290c9380103fc18ba9dc931b92c9bfac506d01))

## [0.10.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.9.0...webdriver-v0.10.0) (2026-12-07)


### Features

* **webdriver:** add QA verbs, dry-run and --say ([#56](https://github.com/alanrsoares/belt/issues/56)) ([9123762](https://github.com/alanrsoares/belt/commit/9123762c6220dbaf6a39b57ab1be4c1036710379))


### Bug Fixes

* **local-common:** keep kill errors off stderr ([9123762](https://github.com/alanrsoares/belt/commit/9123762c6220dbaf6a39b57ab1be4c1036710379))
* **webdriver:** show a card scene's title across a goto ([9123762](https://github.com/alanrsoares/belt/commit/9123762c6220dbaf6a39b57ab1be4c1036710379))

## [0.9.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.8.1...webdriver-v0.9.0) (2026-12-07)


### Features

* **docs:** add starlight docs site ([#50](https://github.com/alanrsoares/belt/issues/50)) ([a3666f3](https://github.com/alanrsoares/belt/commit/a3666f359b9fc8b7be986439111fb722628de21f))
* **docs:** migrate docs to zola and tighten perf ([#51](https://github.com/alanrsoares/belt/issues/51)) ([8db1ccf](https://github.com/alanrsoares/belt/commit/8db1ccfef684ea21f62f1b7e0317cd96b32d9177))

## [0.8.1](https://github.com/alanrsoares/belt/compare/webdriver-v0.8.0...webdriver-v0.8.1) (2026-12-06)


### Bug Fixes

* **webdriver:** cut the recording after the overlay paints ([d3acafd](https://github.com/alanrsoares/belt/commit/d3acafd16c91fa2e3cfd468253fe0c9152d15033))

## [0.8.0](https://github.com/alanrsoares/belt/compare/webdriver-v0.7.1...webdriver-v0.8.0) (2026-12-06)


### Features

* **webdriver:** add mouse drag verbs ([#39](https://github.com/alanrsoares/belt/issues/39)) ([5f5d156](https://github.com/alanrsoares/belt/commit/5f5d156b90428ef218c50fe7d8a61d6548f45240))

## [0.7.1](https://github.com/alanrsoares/belt/compare/webdriver-v0.7.0...webdriver-v0.7.1) (2026-12-04)


### Bug Fixes

* **repo:** use belt- names in tool help and version ([#34](https://github.com/alanrsoares/belt/issues/34)) ([eead2f6](https://github.com/alanrsoares/belt/commit/eead2f6fae0a7407191e83be2b980d2718d86336))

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
