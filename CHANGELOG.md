# Changelog

## [0.10.1](https://github.com/marsderp/d4-dps/compare/v0.10.0...v0.10.1) (2026-12-28)


### Bug fixes

* **deps:** Bump rusqlite from 0.37.0 to 0.44.0 ([#17](https://github.com/marsderp/d4-dps/issues/17)) ([3b673a2](https://github.com/marsderp/d4-dps/commit/3b673a2a12f3e2471d09eda72ed4652ce41aac38))

## [0.10.0](https://github.com/marsderp/d4-dps/compare/v0.9.1...v0.10.0) (2026-12-23)


### Features

* **overlay:** show an icon while an update is available ([d3818dd](https://github.com/marsderp/d4-dps/commit/d3818dd102ac63b4f5ae7de22d924a35694dad85))

## [0.9.1](https://github.com/marsderp/d4-dps/compare/v0.9.0...v0.9.1) (2026-12-21)


### Bug fixes

* **ui:** thin dark scrollbars without arrow buttons ([807cfc3](https://github.com/marsderp/d4-dps/commit/807cfc3c834adad94751394cd91956e31b8b5b82))

## [0.9.0](https://github.com/marsderp/d4-dps/compare/v0.8.0...v0.9.0) (2026-12-20)


### Features

* **app:** new app icon, tray capturing icon and header logo ([#12](https://github.com/marsderp/d4-dps/issues/12)) ([73aebbd](https://github.com/marsderp/d4-dps/commit/73aebbd2d60df646c5fadeaa5a88827d5a37d8e4))
* **tray:** red capturing icon while damage is being read ([28a7767](https://github.com/marsderp/d4-dps/commit/28a77671140bb928ce8400c11595ced6f148d320))


### Bug fixes

* **meter:** don't read damage while the inventory is open ([6bea276](https://github.com/marsderp/d4-dps/commit/6bea276d9e8aa9626e58537c594eede4bd879d0f))

## [0.8.0](https://github.com/marsderp/d4-dps/compare/v0.7.0...v0.8.0) (2026-12-20)


### Features

* **debug:** "Save hit snapshots" setting writes each counted hit's crop and value ([7cce3ff](https://github.com/marsderp/d4-dps/commit/7cce3ff2bb7a6b5dd9ba1797aef0ab1276e29e8e))
* **overlay:** keep the last run's summary with a DPS sparkline; Current tab shows the latest session ([3baeb10](https://github.com/marsderp/d4-dps/commit/3baeb1078038814a163082a8a96a1ddee6f96e37))

## [0.7.0](https://github.com/marsderp/d4-dps/compare/v0.6.1...v0.7.0) (2026-12-20)


### Features

* **activity:** Nightmare Dungeons and Helltide as whole-run activities ([e30695d](https://github.com/marsderp/d4-dps/commit/e30695d153004730f4527b603a254480a442bb86))
* **overlay:** show the current activity ([c7552cd](https://github.com/marsderp/d4-dps/commit/c7552cd9ae072820825daf3e6361baad6d600021))

## [0.6.1](https://github.com/marsderp/d4-dps/compare/v0.6.0...v0.6.1) (2026-12-20)


### Bug fixes

* **capture:** read damage only while Diablo IV is the active window ([accc106](https://github.com/marsderp/d4-dps/commit/accc10642b17e2ab9f3d613797d4ed138bee097d))

## [0.6.0](https://github.com/marsderp/d4-dps/compare/v0.5.1...v0.6.0) (2026-12-20)


### Features

* **sessions:** recover a fight cut off by an app crash or Windows shutdown ([d75499d](https://github.com/marsderp/d4-dps/commit/d75499d2a4445ef0af8f518d54afe3a8c2e63010))
* **sessions:** select, select all and delete sessions; Compare button on each session ([8fd6fa7](https://github.com/marsderp/d4-dps/commit/8fd6fa7227fafb14fca5e4aec08089f71f584422))


### Bug fixes

* **activity:** keep a Pit or Tower run one session across floors and loading screens ([dff0f7b](https://github.com/marsderp/d4-dps/commit/dff0f7b34f5780296be4d144a064a3f3f5fd9ede))
* **live:** clear the live numbers and recent hits when a fight ends by itself ([2c55136](https://github.com/marsderp/d4-dps/commit/2c55136b03bcf7d1d5a193d10084a405cce0fb0a))
* **settings:** never show a blank Settings page; reload settings or show the error ([ac0035a](https://github.com/marsderp/d4-dps/commit/ac0035a6657946c8ef7a263b946918cbfca337f6))

## [0.5.1](https://github.com/marsderp/d4-dps/compare/v0.5.0...v0.5.1) (2026-12-20)


### Bug fixes

* **activity:** stop the fight as soon as a Pit or Tower run is cleared ([28794af](https://github.com/marsderp/d4-dps/commit/28794af2a00cc17d94e5d6b9c465f2171e931c9c))

## [0.5.0](https://github.com/marsderp/d4-dps/compare/v0.4.1...v0.5.0) (2026-12-20)


### Features

* portable build that runs without installing and updates itself in place ([d595b07](https://github.com/marsderp/d4-dps/commit/d595b0706b5cefad330853602db09592ab24f726))

## [0.4.1](https://github.com/marsderp/d4-dps/compare/v0.4.0...v0.4.1) (2026-12-20)


### Bug fixes

* **updater:** add the update signing key so the app can update itself ([302bb35](https://github.com/marsderp/d4-dps/commit/302bb35c0cdb4d7eebff7633a40637d57ca818f9))

## [0.4.0](https://github.com/marsderp/d4-dps/compare/v0.3.0...v0.4.0) (2026-12-20)


### Features

* **activity:** end Pit and Tower sessions on "Dungeon cleared", abort after 5 s ([243b823](https://github.com/marsderp/d4-dps/commit/243b823d14f0a1741bf67352452bf2e6250bb1f5))
* **capture:** follow the screen Diablo IV is on, with a visual screen picker ([cca06e1](https://github.com/marsderp/d4-dps/commit/cca06e1970e7db6c5592ccf689073d05970118d2))
* **sessions:** compare inside the Sessions view; tick a second session to compare ([26ba93e](https://github.com/marsderp/d4-dps/commit/26ba93ebdcaf59e9ee4338d964ba9271d39fcf33))
* **settings:** count white numbers by default ([d50aa07](https://github.com/marsderp/d4-dps/commit/d50aa07d2a182ba5f092eaace30a8c68045ec077))


### Bug fixes

* **sessions:** load session details again ([d75494f](https://github.com/marsderp/d4-dps/commit/d75494f634cf2afdc1f5a5f24df36ca387a43172))

## [0.3.0](https://github.com/marsderp/d4-dps/compare/v0.2.0...v0.3.0) (2026-12-20)


### Features

* overlay shows only during a fight, with a more opaque background ([910e27c](https://github.com/marsderp/d4-dps/commit/910e27c6d9ac5f47c691ae264f6d789b17fe514b))
* remove updater leftovers from %TEMP% ([3c42d72](https://github.com/marsderp/d4-dps/commit/3c42d72f01a2f6048d9518d7c1445a96e75d8f56))


### Bug fixes

* hide the overlay whenever Diablo IV is not the active window ([dcbc1dc](https://github.com/marsderp/d4-dps/commit/dcbc1dc4e2b32b364f3873fc1caf4cf5e2f4532e))
* sessions view showed "null" above the stats ([cdd8045](https://github.com/marsderp/d4-dps/commit/cdd8045fb70487681535148be6031b4b1147c3fc))

## [0.2.0](https://github.com/marsderp/d4-dps/compare/v0.1.0...v0.2.0) (2026-12-20)


### Features

* screen-only Diablo IV DPS meter prototype ([372510b](https://github.com/marsderp/d4-dps/commit/372510b5015773a3de837cf0899019449d64f95c))
* T glyphs, huge and bugged numbers, full-number mode ([21ab367](https://github.com/marsderp/d4-dps/commit/21ab3677af559a434e5cba8d92e6ccb30cb9e7d9))


### Bug fixes

* calibrate from 1440p Pit recording ([01c38cb](https://github.com/marsderp/d4-dps/commit/01c38cb6da869415ede23653ffa99d859e1b75a3))
* read video replays reliably and keep runs through menus ([7b843d7](https://github.com/marsderp/d4-dps/commit/7b843d75824a2d36191bbdd952287725d73c7ca8))
