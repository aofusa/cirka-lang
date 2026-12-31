# FEAT-0352: 配布 D3: Linux から macOS へのリンク (Open SDK)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §5 (ADR-404)

## 概要

Linux の上で、Open SDK 11.3 (`dist/pins.toml` で固定) を使って macOS の 2 つの CPU 向けにリンクできるようにする。今は ADR-262 により、Linux から macOS へのリンクを誤りにしている。

## 作業内容

- [x] ドライバ: `clang --target=<arm64|x86_64>-apple-macosx11.0.0 -isysroot <sysroot>/macos/MacOSX11.3.sdk` と `ld64.lld` でのリンク (23 §5.9)。利用者が `SDKROOT` を与えたときは、それを使う (23 §5.7)
- [x] ADR-262 を改める (`00-overview.md`・`07-backend.md`)
- [x] 署名: arm64 の出力に要る ad-hoc の署名を、`ld64.lld` が付けるか、別に付けるかを決める (23 §5.7)
- [x] ランタイムが使う libSystem の記号の一覧を試験にする (23 §5.5)
- [x] 出力に SDK 由来のオブジェクトが入らない (stub だけにリンクする) ことの検査
- [ ] Open SDK が使えないときの代案 (23 §5.2: 自作の stub → `SDKROOT` → オブジェクトだけ) の用意

## 受け入れ条件

- [ ] Linux の上で、macOS の 2 つの CPU 向けに、hello と例題がリンクできる (試験)
- [ ] **アーカイブの `ld64.lld` (`lld` への記号リンク。llvm-mingw に `ld64.lld` はなく、Linux・macOS のアーカイブとクロスイメージが足す。23 §8.1・ADR-422) でリンクした macOS のプログラムが、D3 の検査 (この受け入れ条件の各項と、FEAT-0353 の実機の確認の前提) を通る。clang が `-fuse-ld=lld` で `ld64.lld` を見つけることもここで確かめる** (D1a では未確認)
- [ ] 出力が参照する記号が試験の一覧に収まり、SDK のオブジェクトが入っていない (試験)
- [ ] `SDKROOT` を与えたとき、それが使われる (試験)
- [x] ADR-262 と設計書が改められている
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
- 本物の Mac での確認は FEAT-0353 (D4) で行う。

### 実装のメモ (2026-12-31、`feat/p5-d3`。何も動かさずに書いた。CI が最初のビルド)

**したこと:**
- ドライバ (`Config::macos_sdk`、`Layout::macos_sdk`、`native::{macos_sdk_args, cfg_link_args}`、`pipeline::linkable`・`check_linkable`、`layout::check_target_parts`)。規則は 23 §5.7・07-backend.md §6: SDK は `SDKROOT`、なければ配置の `lib/cirka/sysroot/macos/MacOSX11.3.sdk`。macOS のターゲットは SDK があればホストによらずリンクできる。リンク行は `-isysroot <SDK>` と、Apple の clang でなければ `-fuse-ld=lld`。Mac で SDK がなければ今までのまま。Mac でなくて SDK がなければ、`SDKROOT` と配置の部品を名指す誤り (パニックしない)。hot/cold の回避策 (ADR-274) は Apple の clang だけで、変えていない。
- 固定: `dist/pins.toml` の `[open-sdk]` (23 §5.3 の値。URL は GitHub の配布物の URL の規則で組んだもので、まだ取得していない)。`Dockerfile` (開発・CI のイメージ) が取得してバイト数と SHA-256 を確かめ、展開して `CIRKA_OPEN_SDK_DIR` (`/opt/macos-open-sdk/MacOSX11.3.sdk`) を設定する。`.env.sample` に説明。
- 試験: `tests/macos_link.rs` (`misc` の区画。`scripts/ci-plan.py` の `misc` に `test macos_link` を足した。`ci.sh` の段階は変えていない)、`tests/macos/libsystem-symbols.txt`。古い ADR-262 の試験 (`cli.rs` の `other_targets_do_not_link_yet`、`tests/targets.rs`、`layout.rs`) は新しい規則に直した。
- 設計: ADR-262・ADR-404 の追記、07-backend.md、23 §1.1・§5.1・§5.7・§5.9・§5.10・§11・§14。

**CI が見せるべきこと (どれも未確認):**
1. イメージのビルドが通る: URL (タグ `c5f472a`) が取れ、バイト数と SHA-256 が合い、配布物に `usr/lib/libSystem.B.tbd` がある。ログの配布物の一覧に `LICENSES.md` があるか。
2. `macos_arm64_programs_link_on_linux`・`macos_x86_64_programs_link_on_linux` が通る: clang が `ld64.lld` を見つける、`-lm`・`-lpthread` が Open SDK で解決される (ないと `library not found for -lm`)、6 つのプログラムが通常の最適化でリンクできる (hot/cold の回避策が要らない)。
3. 記号の一覧: 漏れた記号があれば、2 つの試験 (`macos_*_programs_link_on_linux`、`the_runtime_uses_only_listed_libsystem_symbols`) がまとめて報告する。一覧に足す前に、macOS 11.0 にあるかを確かめる。
4. リンクの地図の形 (`# Object files:`、`[ n] path`) が想定どおりか。違えば `macos_link.rs` の `map_objects` を直す。
5. `LC_BUILD_VERSION` の minos が 11.0、arm64 に `LC_CODE_SIGNATURE`、読み込む dylib が `/usr/lib` の libSystem だけ。
6. `skipped:` の行が出ていないこと (`CIRKA_OPEN_SDK_DIR` がイメージにある。出れば `forbid` で区画が失敗する)。

**査読 1 の修正 (2026-12-31、何も動かさずに書いた):** 記号の一覧に `_bzero`・`___bzero` を足した (ほかの Darwin の libcall はランタイムが作らないことをソースで確かめ、理由を一覧に書いた)。出力の未定義の記号は `llvm-nm` を `-u` なしで読む。リンクの地図は `<SDK>/usr/lib/` の `.tbd` を 1 つ以上求め、ほかの SDK のファイルを拒む。`SDKROOT` の試験は壊れた stub の偽の SDK で、lld の誤りがそのパスを名指すことを見る。`ci.yml` の `forbid` に `CIRKA_OPEN_SDK_DIR is not set` を足した。Mac では `-fuse-ld=lld` を配置の clang のときだけ足す (`Config::clang_in_layout`、ADR-262)。

**D4・D5 に残すこと:**
- D4 (FEAT-0353): 本物の Mac で動かす。ランタイムの記号 (特に `getentropy`・`_Unwind_*`・`___chkstk_darwin`・`__tlv_bootstrap`) が Open SDK の stub にあり、macOS 11.0 にあること。ad-hoc 署名のプログラムが Mac で起動すること。配布物の木のハッシュの再現と `dist/open-sdk.files.sha256`。
- D5 (FEAT-0354): `docker/Dockerfile.macos` の SDK を Open SDK に替える。
- 代案 C (自作の stub) は作っていない。Open SDK が使えないと分かったときの作業。
- Mac のホストで、同梱の clang・lld・Open SDK (アーカイブ) を使うリンクは、配置の単位 (FEAT-0347) が試す。この単位は規則と引数までを試験した。
