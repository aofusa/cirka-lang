# FEAT-0347: Release のワークフロー (OS ごとの `cirka` のアーカイブと SHA-256)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345, FEAT-0350 (D1)・FEAT-0351 (D2)・FEAT-0352 (D3)・FEAT-0353 (D4)・FEAT-0354 (D5 の確認。うまくいかなくても公開は止めない)
- 設計: [23-distribution.md](../../design/23-distribution.md) §6・§8・§10 (ADR-405・406・408)

## 概要

`cirkalang-v0.x.y` のタグの push で、linux x86_64・windows x86_64・macos universal の `cirka` のアーカイブ (標準ライブラリ・ランタイム・clang と lld・ライセンス・例題を含む) と、それぞれの SHA-256 を作り、公開の前の検査を通ったものだけを GitHub の Release に付ける。`cirka`・標準ライブラリ・ランタイムは FEAT-0348 の 2 つのイメージ (軽い・クロス) と同じ 1 回のビルドから取る。**この実装は公開しない。公開はレビューとタグのあとに所有者が許したときだけ** (下の「公開」)。

## 作業内容

- [ ] `.github/workflows/release.yml` (`plan`・`products`・`archives`・`image-build` への受け渡し・`scan`・`test`・`publish-release`)。`workflow_dispatch` (公開しない) も。環境 `release` を使い、必須の承認者は置かない
- [ ] `dist/pins.toml` (llvm-mingw のリリース・mingw-w64 の部品・Open SDK (リリース `c5f472a`・コミット・`MacOSX11.3-open-sdk-c5f472a.tar.xz` の URL・バイト数・SHA-256 `a9b04233…e038`)・取得するファイルの URL・バイト数・SHA-256)、`dist/manifest.txt` (許すパス)、`dist/external.files.sha256` (SHA-256 で固定した外部のファイルのパスとハッシュ)、`dist/open-sdk.files.sha256` (配布物の木。D4 が作る)
- [ ] `scripts/dist-archive.sh` (3 つのアーカイブの組み立て、LLVM の道具と共有ライブラリの取り出し、`lib_roots()` からの標準ライブラリのディレクトリの取得、SHA-256 と `SHA256SUMS`)
- [ ] Open SDK の組み込み (固定した配布物の SHA-256 の確認・展開・`lib/cirka/sysroot/macos/`)、`share/licenses/open-sdk/` (SDK の `usr/share/licenses/open-sdk/` とリポジトリの `LICENSE`) と `SOURCE-OFFER.txt` (リポジトリのコミット・`data/manifests/` の固定・LLVM と Swift と xz のタグ。配布を続ける間と最後の配布から 12 か月、入手先が使えることの確認)
  - 配布物の `LICENSES.md` が「no license text found」とする libiconv (`libiconv-59`) と ncurses (`ncurses-57`) のライセンス文を、別に用意して足す (配布物の `usr/share/licenses/open-sdk/libiconv/`・`ncurses/` は空。23 §5.6。D4 で見つけた)
- [ ] mingw-w64 の部品の組み込みと `share/licenses/mingw-w64/` (D2 がファイルごとに確かめた一覧に従う)
  - D2 の単位 4b が決めた形に従う (23 §4.5「レビューの決定」): sysroot は 13 ファイルだけで、`libmingwex.a` は Cephes の 10 メンバーを抜いたもの (`scripts/build-mingw-layout.sh`)。`share/licenses/` に置く文は `dist/licenses/` にある (`mingw-w64/`: ルートの 3 つの文・`strtok_r`・Marshall・`libmingwex.a` の変更の通知、`llvm-project/{libunwind,compiler-rt}/LICENSE.TXT`)。
- [ ] **公開の前の SPDX の確認 (23 §4.5 の問い 4。レビューの条件):** 配る `libunwind.a` と `libclang_rt.builtins-x86_64.a` の各メンバーの元のソースを、llvm-project の `llvmorg-23.1.8` (llvm-mingw 20261215 の `build-llvm.sh` の `LLVM_VERSION`) の木で引き、各ファイルの SPDX の行 (`SPDX-License-Identifier`) を確かめる。LLVM の標準 (`Apache-2.0 WITH LLVM-exception`) と違うものがあれば、その文を `share/licenses/` に足す。
- [ ] z3 の組み込み: 版は **4.8.16** (D1a が決めた。`dist/pins.toml` の `[z3-4.8.16]`。ADR-422)。Linux と macOS は公式の配布物 (MIT) を SHA-256 で固定して `libexec/z3` と `share/licenses/z3/` に置く。Linux のものが glibc 2.34 を超えるなら、`ubuntu:22.04` の上でビルドしたものを使う (23 §8.3)。**macOS は CPU ごとの 2 つの zip を、アーカイブを作るイメージの LLVM 23 の `llvm-lipo` で 1 つの universal にまとめる** (llvm-mingw に `llvm-lipo` はない)。イメージ (FEAT-0348) も同じ z3 を使う。libclang は入れない
- [ ] **Windows の z3 (公式の配布物は使わない):** 公式の Windows の z3 は `msvcp140.dll`・`vcruntime140.dll`・`vcruntime140_1.dll` (Microsoft の C++ ランタイム) を同梱し、23 §3 の方針 (Microsoft の CRT をアーカイブにもイメージにも入れない) に反する。クロスイメージの上で、llvm-mingw (UCRT。libc++ は静的にリンク) で **z3 4.8.16 をソースからビルド** (ソースは z3 の 4.8.16 のソースのアーカイブを SHA-256 で固定し、FEAT-0347 の完了までに `dist/pins.toml` に書く。`LICENSE.txt` を `share/licenses/z3/` に置く) して `libexec/z3.exe` に置く。**ビルドが失敗したら、Windows のアーカイブは z3 なしで出す** (検証を使うと、23 §7 の誤りが z3 と `CIRKA_Z3` を名指す。公開は止めない)。結果 (ビルドできたか、import 表に Microsoft の DLL がないか) をメモに書く
- [x] `scripts/dist-scan.py` (許す一覧・入れないファイル・ローカルのパスとホストの情報 (私たちが作ったファイルだけ。SHA-256 で固定した外部のファイルはハッシュで調べる)・Microsoft と Apple のファイル (名前とハッシュ。Open SDK の一覧を先に許し、一覧にないものだけをハッシュで拒む)・`.lib`・`.a` のメンバーと PE の中身・秘密の形・ライセンス文・ELF の `GLIBC_2.x` の最大)
- [ ] ライセンス文の収集 (`share/licenses/`)、README (下限の glibc・隔離の属性・SmartScreen を含む)、例題
- [ ] 版の確認 (タグ・`Cargo.toml`・`CHANGELOG.md`・`cirka --version`) と、`latest` を動かすかの判定 (既存の Release の最高の版か)
- [ ] 公開の前の検査 (23 §10.5 の 6b) に、Linux のアーカイブの `readelf` で読む `GLIBC_` と `GLIBCXX_` の最大が、23 §6.1 の値 (`GLIBC_2.34` 以下、`GLIBCXX_3.4.30` 以下) を超えないことを足す。`cirka`・ランタイムが `GLIBC_2.35` を要るときは、測った記号と理由を書いて上限を緩めるか、2.34 に収まるようにビルドを直す (23 §6.1。緩めたら下限の表明も書き直す)
- [ ] Linux 向けのリンクと部品の確認を合わせる (FEAT-0350 のレビューの (1)): 部品の確認は `libexec/llvm/bin/ld.lld` を求めるが、`unix_link_args` は `-fuse-ld=lld` を付けず、clang が選ぶシステムの `ld` でリンクする。レイアウトの clang を使うときだけ `-fuse-ld=lld` を付ける (環境変数で道具を指したときの動作は変えない) か、Linux の `ld.lld` の確認を外す。binutils のない機械 (受け入れ条件の、展開した Linux のアーカイブの試験) で、linux 向けのリンクが通ることで確かめる
- [x] `cirka-bindgen` の clang の探し方をレイアウトに合わせる (FEAT-0350 のレビューの (2)): `resource_dir` は `CIRKA_CLANG` か PATH の `clang-23` だけを見て、レイアウトの `libexec/llvm/bin/` の clang を探さない。アーカイブに libclang を入れるかどうかと一緒に決める **決定 (R3): libclang はアーカイブに入れない (23 §8.3)。`resource_dir` は `CIRKA_CLANG` → 配置の `libexec/llvm/bin/clang` → PATH の `clang-<版>` の順に探す** (`Env::from_lookup_in`)
- [ ] 試験 (`misc`): `plan` の入出力、アーカイブの配置、スキャンの失敗の例、ワークフローの権限と固定の検査

## 受け入れ条件

- [x] `plan` が、`cirkalang-v0.0.3`・`cirkalang-v0.1.1`・`cirkalang-v0.7.12` を通し、`cirkalang-v1.0.0`・`cirkalang-v0.0.x`・`cirkalang-v0.01.2`・版が `Cargo.toml` や `CHANGELOG.md` と違うタグを拒む (試験)
- [x] `plan` が、既存の Release より低い版では `latest` を動かさない、と判定する (試験: 既存の版の集合を与えて、高い版・低い版・同じ版で判定が変わる)
- [x] `release.yml` の権限が、全体で `contents: read`、`contents: write` は `publish-release` の 1 ジョブだけであり、`packages: write` を持つのは FEAT-0348 の公開のジョブだけである (試験が YAML を読んで確かめる)
- [x] `release.yml` の `uses:` がすべて 40 桁の SHA で固定され、`actions/checkout`・`actions/upload-artifact`・`actions/download-artifact` 以外がない (試験)
- [x] 公開の 2 つのジョブが `scan`・`test` に依存し、環境 `release` を指し、`push` のタグのときだけ動く。必須の承認者を前提にしない。`workflow_dispatch` は何も公開しない (試験)
- [ ] 3 つのアーカイブが `cirka-<版>-<os>-<arch>.{tar.xz,zip}` (macOS は `macos-universal`) の名前と、23 §8.2・§8.3 の配置で作られ、各 `.sha256` と `SHA256SUMS` が `sha256sum -c` で通る (`workflow_dispatch` の実行と配置の試験)
- [ ] 各アーカイブの `lib/cirkalang/` の直下のディレクトリの集合が `crates/cirka/src/lib.rs` の `lib_roots()` と等しい (試験。手で書いた一覧を使わない)
- [ ] 各アーカイブが持つランタイムが 23 §8.3 の表のとおり (Linux は 4 つの triple、Windows は windows だけ、macOS は 2 つの macos だけ)
- [ ] 展開した Linux のアーカイブで、環境変数なしに hello と例題が linux・windows・macos 向けにビルドでき、linux 向けは実行できる。`ubuntu:22.04` と `debian:12` のコンテナの上で `cirka --version` と hello のビルドと実行が通る
- [ ] Linux と macOS のアーカイブに z3 4.8.16 があり (macOS は universal)、展開した Linux のアーカイブで、証明を使う例題が環境変数なしに検証される (`ubuntu:22.04` と `debian:12` の上でも)。Linux の z3 の `GLIBC_2.x` の最大が 2.34 以下 (`dist-scan.py`)
- [ ] Windows のアーカイブの z3 は、llvm-mingw でビルドしたもので、import 表に `MSVCP*`・`VCRUNTIME*` がない (試験)。ビルドが失敗したときは z3 なしで出て、検証が z3 と `CIRKA_Z3` を名指す誤りになり、公開は止まらない (試験。ビルドの失敗は、ビルドを飛ばす設定で再現する)
- [x] Linux のアーカイブの `GLIBC_` と `GLIBCXX_` の最大が、`readelf` で、23 §6.1 の値を超えない (`dist-scan.py` の試験。超える ELF を入れたダミーの木を拒む)
- [ ] 公開の前に、配る z3 そのもの (3 つのアーカイブとイメージで同じ版) で、証明の試験 (`tests/cirkalang/verify` の `cirkalang-verify-pass` と `cirkalang-verify-fail`、および `tests/achc/verify`。23 §8.3) を全部流し、期待と同じになる (`CIRKA_VERIFY_RLIMIT` は開発用と同じ値)。開発用の 4.8.12 と違う版 (4.8.16) を選んだので、**結果が 4.8.12 と違うときは、CI を 4.8.16 に移すかをコーディネータが決める** (`rlimit` の数え方が同じかは未確認。23 §14 の 18)。違いがなくても、結果をメモに書く
- [ ] 展開した macOS・Windows のアーカイブで、環境変数なしに、`cirka --version` と、自分の OS 向けの hello のビルドが動く (hosted のランナーまたは今の遠隔の手順。CI の条件にしない)
- [x] `dist-scan.py` が、`.env`・`/home/<名前>`・Microsoft の `libcmt.lib` 相当・Microsoft の CRT のオブジェクトを含む `.lib`・Apple の SDK のファイル (Open SDK の一覧にないもの。一覧と同じ名前でハッシュが違うもの。Apple の SDK と同じバイト列で一覧にないもの)・許す一覧にないファイル・ライセンス文の不足・`GLIBC_2.36` を要る ELF を入れたダミーの木を拒み、Open SDK の木そのものと正しい木を通す (試験。Apple・Microsoft のファイルの代わりに、試験が作るダミーを使う)
- [x] SHA-256 で固定した外部のファイルが、CI のランナーのホームのパスのような文字列 (23 §10.5 の項目 3 の形) や IPv4 に見える版の番号を含んでも、文字列の検査で落ちず、ハッシュの不一致でだけ落ちる (試験)
- [ ] Open SDK の組み込みで、固定した SHA-256 と違う配布物を拒み、`SOURCE-OFFER.txt` とライセンス文が欠けた木を `dist-scan.py` が拒む (試験)
- [ ] アーカイブの実際の大きさが記録されている (LLVM の道具の閉包と `lld-link`・`ld64.lld` の代わりは D1a が静的に記録した。FEAT-0350 のメモ、23 §8.1・§14)
- [ ] テストを追加し `scripts/ci.sh` が通る

## 公開 (このチケットの完了の条件ではない。レビューのあと、所有者の許可が要る)

- [ ] FEAT-0347・FEAT-0348 のレビューが通った
- [ ] 環境 `release` を、設定できれば `cirkalang-v*` のタグに限った (所有者の設定。必須の承認者は置かない)
- [ ] 所有者が許したタグを push した (タグは AGENTS.md の運用に従う)
- [ ] Release ができ、SHA-256 を取り直して確かめた

## メモ

- Release を作ることは、これまでの運用 (タグだけ) と違う。所有者の 2026-12-28 の指示による。歯止めは所有者が許したタグの push (承認者を置く環境の承認は求めない)。
- Windows は mingw-w64 (UCRT)。Microsoft の SDK も CRT も使わないので、配布のビルドに xwin はない。公開する `cirka.exe` は gnullvm で作る (D2)。
- 「不明」(23 §14 の 1〜6) は、公開の前に所有者が確かめる。特に APSL 2.0 の義務 (4)・Open SDK の言明の確認 (3)・mingw-w64 の部品のライセンス (6) は、D4・D2 の結果とともに報告する。
- 2026-12-31: FEAT-0351 (D2) の受け入れ条件「ランタイムと出力に Microsoft の CRT のオブジェクトがない (試験)」を、ここに移した。受け入れ条件「`dist-scan.py` が、…Microsoft の CRT のオブジェクトを含む `.lib`…を拒み」の試験と、実際の 3 つのアーカイブでの 23 §10.5 の (d) で満たす。利用者のリンクが読むのはアーカイブのファイルと利用者自身の FFI のファイルだけなので、出力の分も覆う。また、BUG-0352 (mingw の形のリンクで lld の警告が利用者に見えない) は、公開の前に直す。
- 2026-12-31 R1 (`feat/p5-r1`、80dfb065 から。CI は未実行): `plan`・`release.yml` の骨組み・静的な検査・試験を作った。作業内容のチェックは、後の単位で終わるので付けていない。
  - **作ったもの**: `scripts/release-plan.py` (タグのモードと `--dispatch`。タグの形・`Cargo.toml` の版と完全に等しいこと (`-dev` は拒む)・`CHANGELOG.md` の見出し・タグのコミットが `origin/main` の祖先であること・同じ版の Release があれば `already-released`・`latest` は既存のすべてのタグと Release より数の順で高いときだけ)、`scripts/release-notes.py` (`CHANGELOG.md` の節を切る)、`.github/workflows/release.yml` (`plan`・stub 4 つ・`publish-release`)、`scripts/check-release-workflow.py` (規則 a〜j、23 §10.2)、`tests/dist.rs` (`tests/Cargo.toml` と `scripts/ci-plan.py` の `misc` に足した)。設計書は 23 §10.1・§10.2・§10.7、10-testing §6.1、ADR-428。
  - **ついでに足した検査**: 規則 (h) は、write のジョブの `steps` の `if` と、そのジョブが (間接に) `needs` するジョブの `if` にも `always()` などを禁じる (公開のステップが、確かめに落ちたあとで動くのを防ぐ)。`publish-release` のチェックアウトは `persist-credentials: false`。
  - **ticks**: 受け入れ条件の 5 つ (`plan` の受け入れと拒み・`latest`・権限・`uses:`・公開のジョブの歯止め)。
  - **残り**: R2 `dist-scan.py`、R3 ドライバ・bindgen の追従 (FEAT-0350 のレビュー)、R4 `products` (Linux は `ubuntu:22.04`)、R5 `dist-archive.sh`、R6 Windows の z3、R7 ライセンス・`SOURCE-OFFER.txt`・README・例題・許す一覧・SPDX の確認、R8 `release.yml` をつなぐ (`products`・`archives`・`scan`・`test` を本物にし、`tests/dist.rs` の stub の試験を外す。`cirka --version` の確認、`publish-release` が `scan`・`test` の見た `SHA256SUMS` のハッシュを確かめる (オ))、R9 ほかのホストでの確認と閉じ。
  - **査読の 1 回目と修正** (2027-01-01): 査読が文字列の鋳型の `if` (`… && ${{ … }}`・`${{ success() }} || true`) を通す穴を見つけた。規則 (k) `k-if-template`・(l) `l-job-chain` を足し、(j) を `shell`・`working-directory` と `defaults.run` に、(g) を `secrets` の語と `github['token']` に広げ、(d) に `needs.plan.outputs.publish == 'true'` を要求させた。`release-plan.py` は `--commit` を `rev-parse ^{commit}` で解決する (注記付きタグの id も受け、解決できなければ名指して止める)。23 §10 に、この検査がタグの持つ `release.yml` を使う限界と、タグのルール (tag ruleset) を選択肢として書いた。規則ごとの壊した写しの試験を足した。
  - **査読の 3 回目と修正** (2027-01-01): 規則 (g) は write のないジョブで `github` を `github.<名前>` (名前は `token` でない) 以外の形 (`toJSON(github)`・`github[…]`・`github.*`・裸の `github`) で使うことを拒み、新しい規則 (m) `m-key-case` は構造のキーが小文字であること (GitHub の扱いに依らない) を求める。`tests/dist.rs` に 2 つの試験を足した。
  - **査読の 4 回目と修正** (2027-01-01): 指摘 1 件を直した。規則 (g) の式の切り出しが、文字列の中の `}}` で式を終えていた (`${{ format('}}', toJSON(github)) }}` が通った)。GitHub と同じく、文字列の外の最初の `}}` で終える (`'` ごとに文字列の中と外が入れ替わる)。終わらない式は文字の終わりまでを式とする。`tests/dist.rs` に 2 件 (落ちる例) と 1 件 (通る例) を足した。
  - **確かめていないこと**: `release.yml` は実際の GitHub では動かしていない (`gh release download` が下書きを取れるか、`gh release list --exclude-drafts --json` の版、`GITHUB_SHA` が注記付きタグの指す先のコミットか、`fetch-depth: 0` で `origin/main` が取れるか、環境 `release` の自動作成)。最初の dispatch の実行 (R9) と、R8 の前の確認で確かめる。試験は Python の 3 つのスクリプトを走らせるだけで、この環境では Rust の試験を動かしていない (スクリプトは手で走らせ、壊した写しの規則ごとの失敗は確かめた) (書式だけ `cargo fmt --all` で整えた)。
- 2027-01-01 R1b (`feat/p5-r1b`、c263323d から。CI は未実行): `scripts/check-release-workflow.py` に規則 (n) `n-container-services`・(o) `o-runs-on` (一覧は `ubuntu-24.04` だけ)・(p) `p-shell` (ステップ・ジョブ・ワークフローの `shell` は、ないか、ちょうど `bash`)・(q) `q-step-if` (どのジョブのステップにも `if` なし。最初は `scan`・`test` だけだった) を足した。どれも既存の規則だけでは拒めない形を拒む (`container`・`services`・`self-hosted`・`bash -c true {0}` など)。試験は `tests/dist.rs` の `the_checker_fails_a_container_or_services_in_a_job` ほか 3 つ。この環境では `cargo` を動かしていないので Rust の試験は動かしていない。壊した写しは Python で同じ置き換えを作って手で動かした。設計書は 23 §10.2。
- 2027-01-01 R1b 修正 1 (初回の審査は FAIL): 壊した写しが通る穴を閉じた。文字: バイト列を UTF-8 で厳密に復号し、Unicode カテゴリ `Z`・`C` の文字 (U+2028・U+2029・U+0085・NBSP・BOM・幅なし・双方向制御・タブ・CR など。空白と `\n` 以外) は行番号つきの `FAIL parse`。規則 (r) `r-env-names` (`env` のキーは固定の一覧だけ。`BASH_ENV`・`SHELLOPTS`・`PATH` を拒む)・(s) `s-env-files` (`run` に `GITHUB_ENV`・`GITHUB_PATH` なし)・(t) `t-with-keys` (`with` のキーはアクションごとの一覧だけ) を足し、(p) はワークフローの `defaults.run.shell: bash` を必須にし、(q) は `q-gate-steps` から `q-step-if` (全ジョブ) に改めた。試験は `tests/dist.rs` の R1b の試験のあと (`the_checker_fails_a_character_yaml_reads_as_a_break_a_space_or_nothing` ほか 5 つ)。`cargo` は動かしていないので、Rust の試験と同じ置き換えを Python で作って手で動かした。設計書は 23 §10.2。
- 2027-01-01 R1b 修正 2 (2 回目の査読の軽微な指摘): タブと CR の `FAIL parse` に行番号を付けた。`s-env-files` は文字列の防護で、名前を間接的に組み立てる `run` は防がないと docstring と 23 §10.2 に書いた。`m-key-case` の対象外の `env`・`with` は (r と t が閉じた一覧に限る) と注記した。`l-job-chain` は `publish-release` 以外のどのジョブにも `if` を許さない (`products` や `archives` の `if: false` は後のジョブを飛ばして緑のまま何も作らない。安全側だが静か)。試験は `products` と `plan` の `if: false`、タブの行番号、CR の行 (`line 1`)。`cargo` は動かしていない。
- 2027-01-01 R3 (`feat/p5-r3`、`integ/p5-b352-r1` の 2d90bb3e から。CI は未実行): ドライバと bindgen の追従 (FEAT-0350 のレビューの (1)(2))。`unix_link_args` に `clang_in_layout` を渡し、配置の clang のときだけ Linux のリンクに `-fuse-ld=lld` を足す (`CIRKA_CLANG`・PATH の clang と macOS・Windows は今までどおり)。`cirka-bindgen` の `Env::from_lookup_in` が `CIRKA_CLANG` → 配置の clang → PATH の順に選ぶ (ドライバには依存せず、規則を繰り返した)。同じ規則 (`links_with_layout_lld`) を `cdylib` のリンク (引数を `cdylib_link_args` に分けた) と `staticlib` の再配置可能なリンク (`relocatable_link_args`) にも当てた (どちらも clang でリンクするので、binutils のない機械ではシステムの `ld` がない)。試験は `linux_link_uses_lld_for_the_layouts_clang_only`・`library_links_use_lld_for_the_layouts_clang_only` (native.rs) と `resource_dir_looks_at_the_variable_then_the_layout_then_path` (bindgen)。**Linux の作業内容 (`-fuse-ld=lld`) は、コードは終わったが、binutils のない機械でのリンクの確認は R8 が行うので、チェックは付けていない。**
- 2027-01-01 R2 (`feat/p5-r2`、`feat/p5-r3` から。CI は未実行): `scripts/dist-scan.py` を作った。23 §10.5 の 1〜6b と、記号リンク・装置の検査 `links` を、許す一覧 (`--manifest`、節は `linux`・`windows`・`macos`・`light`・`full`)・外部の一覧・Open SDK の 2 つの一覧・ライセンスの一覧・任意の Apple の一覧を引数に取る道具にした (形と終了コードは 23 §10.5 の「作ったとおり」)。失敗は `FAIL <検査> <パス>: <理由>` の 1 行で、**照合した中身は出力しない** (R8 が公開のログで動かすため)。Microsoft の CRT のオブジェクトと PE の import の検査 (4d) は `scripts/check-cross-artifacts.py` の PE と `ar` の読み方を、パスで読み込んで使う (`python3 -I` では `scripts/` が `sys.path` にない)。`tests/dist.rs` (`misc`) に、ダミーの木の試験を足した (`tests/dist/make_inputs.py` が最小の ELF64・PE32+・`ar`・Open SDK の木を作る)。
  - **ticks:** 作業内容の `dist-scan.py`、受け入れ条件の 3 つ (`GLIBC_`/`GLIBCXX_` の最大、`dist-scan.py` の拒む一覧と Open SDK の木・正しい木、固定した外部のファイル)。ただし、Open SDK の木を通す試験は本物の一覧の名前でダミーの中身を使う。固定した配布物そのものの木は R5 と R7 が本物のアーカイブで確かめる。
  - **FEAT-0351 の「Microsoft の CRT のオブジェクトがない」:** 移した試験のうち、ダミーの木の分 (CRT のメンバーを含む `.lib` を拒む。2 つ目の項目) は終わった。本物の 3 つのアーカイブでの 23 §10.5 (d) は、R5 と R7 が動かす。
  - **確かめていないこと:** この環境では `cargo` を動かしていないので、Rust の試験は動かしていない。スクリプトは、木を作って手で動かし、失敗の例と通る例を確かめた (`readelf` で ELF の版の読み取りも確かめた)。実際の LLVM の道具・z3・mingw-w64 の部品 (外部の一覧) への当たりは、R5 の最初の実行が初めて見る。文字列の検査の大きなファイルの速さ (ファイル全体を読む) も、その実行で見る。
  - **修正の 1 回目 (2027-01-01。`dist-scan.py` のレビューの 7 つの穴):** 6b が壊れた ELF (標準エラー・セクションヘッダの欠け) を通していた。`links` が別の記号リンクを通して抜けられ、ループを通していた (成分ごとに木で解くようにした)。項目 2 と 4a が大文字小文字と末尾の `.`・空白に厳密だった。圧縮したファイルの中身を見ていなかった。項目 3 の形 (区切りの重なり・PE の UTF-16LE・ssh の 3 つの場合・先頭が 0 の IPv4) を直した。例題の許しを `share/examples/` と `share/licenses/` に狭めた。4d が長い名前・拡張子・薄い書庫・`(c)` を見落としていた。23 §10.5 の「修正の 1 回目」に書いた。**出てきたこと:** 新しい形は、`lib/cirkalang/std/Std/Net/Http.cirka` (コメントの先頭が 0 の IPv4 の例) と `Url.cirka` (コメントの `userinfo@host:port`) に当たる。この 2 つのコメントは、行の数を変えずに同じ意味で書き換えた (標準ライブラリと例題の追跡されたファイル 87 個で、項目 3 と 5 の形は 0)。2 回目のレビューは PASS_WITH_MINORS。軽微 2 件のうち、`/` で始まり特別なメンバーでも `/<数>` でもない書庫のメンバー名は、読めない名前として 4d で落とすようにした (試験つき)。もう 1 件、ssh の形の候補 1 つに約 175 µs かかる件は、病的なファイル (候補 20 万個で約 41 秒) でだけ遅いので残す。本物のアーカイブでの時間は R5 が測る。`tests/dist.rs` の `the_scan_sources_hold_none_of_the_forms_they_look_for` は、4 つの部分の版の文字列 (最後の部分が 4 桁のもの) を IPv4 と数えて落ちていたので、部分を 1〜3 桁に絞った。Rust の試験は動かしていない (スクリプトは木を作って手で動かした)。
- 2027-01-01 (R1〜R3 が main に入った。c263323d、53081445477 がすべて緑): 状態を in-progress にした。
  - R1 は A1〜A5、R2 は W8・A15・A16、R3 は W13 にチェックを付けた。W12 は R8 の binutils のない実行で付ける。
  - **A12 のチェックは外した。** レビューの定期確認 5 の (3) が、`dist-scan.py` の 6b の穴を見つけたため:
    - `GLIBC_ABI_DT_RELR` のような、数字でない `GLIBC_` の名前 (glibc 2.36 以上が要る) を見ない;
    - `CXXABI_1.3.x` の上限を見ない。
    R4 の直しで、チェッカーの `--system linux` と一緒に試験つきで直し、そこで付け直す。
  - 同じ判定の (2): `check-release-workflow.py` に足す規則 (ジョブの `container`・`services`、決めた名前以外の `runs-on`、`bash` 以外の `shell`) は単位 R1b で入れ、R8 を判定に出す前に入れる。
  - **`release.yml` が main に入ったので、これからは、v0.0.N も含め、所有者の許可なしにタグを push しない** (タグの push が公開のワークフローを動かすため)。
- 2027-01-01 R4 (`feat/p5-r4`、`feat/p5-r2` から。CI は未実行): `docker/Dockerfile.linux` (`ubuntu:22.04` を索引の digest で固定、LLVM なし。`cirka` と 4 つの flavour のランタイム)、`scripts/build-cross.sh linux`、`ci-cross: linux` (60 分、`all` に入らない)、`check-cross-artifacts.py linux` (ELF・4 つのランタイム・`GLIBC_`/`GLIBCXX_` の最大を `dist-scan.py` の読み取りで測り、2.34・3.4.30 を超えれば失敗)、`scripts/dist-products.sh` (`products/<os>/` と `SHA256SUMS`) を作った。23 §6.1・§9.1 と 10-testing §6.3 に書いた。**チェックは付けていない**: `cirka` の `GLIBC_` の実測の最大 (2.35 が出たら記号と決定) は、最初の CI の実行 (`ci-cross: linux`) が出す。`tests/cross_build.rs` の `linux` を未知の系としていた引数の試験は `freebsd` に変えた。`build-cross.sh windows-mingw` は msvc の triple のランタイムを写し出さない (その系の試験は呼び出しの並びを固定している) ので、`dist-products.sh` がそのイメージのステージ `rust` をビルドして `/rt/msvc` を取る。配るファイルの `cirka` は `strip=debuginfo` で作る (mingw のコンパイラと同じ)。標準ライブラリは `products/` に入れず、R5 が木から取る。
- 2027-01-01 R4 修正 1 (CI は未実行): (1) msvc の triple のランタイムは `build-cross.sh windows-mingw --runtime` が写し出す (`Dockerfile.windows-mingw` の `artifact` ステージが `/rt/x86_64-pc-windows-msvc/` を持つ。`--runtime` なしの呼び出しの並びは変えない) ので、`dist-products.sh` は Docker のコマンドを実行しない。上の行の、`dist-products.sh` がステージ `rust` をビルドするという記述と、標準ライブラリを `products/` に入れないという記述は、これで置き換わった。試験 `build_cross_builds_the_mingw_form` の、`windows-mingw --runtime` を拒否する確認は `--tests` だけにした。(2) `cirka` の `strip=debuginfo` は維持し、`check-cross-artifacts.py linux` が `.debug_*`・`.zdebug_*` の節を失敗にする。macOS のユニバーサルの `cirka` は `strip` を指定していない (`Dockerfile.macos` は変えていない)。(3) `products/<os>/` に標準ライブラリ (`lib_roots()` の各ディレクトリの追跡されたファイル) と `lib/cirka/include/cirka_lib.h` を入れ、`SHA256SUMS` に載せる。これで R5 と FEAT-0348 は木から標準ライブラリを取らない。`dist-products.sh` の試験は一時的な git のリポジトリで走らせる。
- 2027-01-01 R4 修正 2 (1 回目のレビューの FAIL への対応。CI は未実行。チェックは付けていない): (1) `check-cross-artifacts.py linux` は、名前が `.debug_`・`.zdebug_` で始まり **読み込まれない** (`SHF_ALLOC` なし) 節だけをデバッグ情報とする (rustc の読み込まれる `.debug_gdb_scripts` は通す)。問題はすべて集め、`GLIBC_`・`GLIBCXX_`・`CXXABI_` の実測の最大を常に出力する。(2) `windows-mingw` のチェックは `rt/` があれば msvc の `cirka_rt.lib` 2 つ (x86-64 の COFF の書庫、互いに違う) を確かめる。(3) Linux の 4 つのランタイムは互いに違い、pic だけが `cirka_rt_init`・`cirka_rt_shutdown` を定義し、debug だけが `cirka debug runtime: ` の文字列を持つ (`debug-rt` には専用の公開記号がないので、文字列を印にした)。(4) 6b と `check-cross-artifacts.py linux` は、必要とする版の項目だけを 1 つの読み取り (`Readelf.needs`) で読み、`CXXABI_1.3.13` を上限にし、数の版でない `GLIBC_`・`GLIBCXX_`・`CXXABI_` の名前 (`GLIBC_ABI_DT_RELR` は glibc 2.36 以降を要る。`GLIBC_PRIVATE`・`CXXABI_TM_1` など) を、名前を挙げて失敗にする。(5) `ci-cross: windows-mingw` は `--runtime` つきで走らせる。(6) `dist-products.sh`: 空の `--from`/`--out`・重なる `--out` の拒否、全系の入力を確かめてから置き換え、`SHA256SUMS` は最上位の 1 つだけを除く、`--from` の `commit.txt` を HEAD と比べて拒む (`--allow-commit-mismatch`)、ライブラリとヘッダが HEAD と違えば拒む。(7) macOS の `cirka` の strip は今どの段階も測っていない。R5 の最初の本物のアーカイブの scan が測る。
- 2027-01-01 R4 修正 3・4 (CI は未実行。チェックは付けていない): 修正 3 は 2 回目のレビューの FAIL (major 1・minor 7) への対応: 6b の読み取りを閉じて失敗にし (見出しの欠落・`Cnt:` と `Name:` の数・`Name index:`)、`commit.txt` は 7 字から 40 字の小文字の 16 進で HEAD の接頭辞に限り、`/` を `--out`・`--from` に拒み、msvc のランタイムの 0x0000 0xFFFF で始まるメンバーは big-object (版 2 以上) に限る。修正 4 は 3 回目のレビューの minor への対応: (1) `Readelf.needs` は見出しの項目数 (`contains N entry/entries:`) を読み、`File:` の数と違えば失敗にする (`contains 0 entries` で `File:` なしは通る。試験と自己試験に 2 つの場合を追加)。(2) `dist-products.sh` の `commits_ok` は、ハッシュでない `commit.txt` の中身を出力しない。(3) `docs/design/23-distribution.md` の §6.1・§9.1・§10.5 に、修正 3 の 4〜6 番と 1 番の決まりを記録した。(4) `Readelf.needs(path, data=None)` は呼び手が持つバイトを受け取り、ファイルを 2 度読まない。
- 2027-01-01 (R1b・R4 が main に入った。03480917): A12 にチェックを付け直した。
  - 6b の直しは R4 の 1fd7989b (試験つき): 版の要求だけを読み、数字でない `GLIBC_`・`GLIBCXX_`・`CXXABI_` の名前を拒み、`CXXABI_` を 1.3.13 までにする。
  - R1b は、レビューの定期確認 5 の (4)(b) の規則を `check-release-workflow.py` に入れた (ジョブの `container`・`services`、決めた名前以外の `runs-on`、`bash` 以外の `shell`、`env`・`with`・ジョブの `if`)。
  - CI:
    - 全体の実行 53095736117 (f339858c): misc の古い assert 1 件 (修正 4 で変わった呼び出しの文字列) と report のほかは、すべて緑 (fmt・clippy・クロス 5 種を含む)。
    - その assert だけを直した (cef9d509) 03480917 の misc だけの実行 53104126319 は緑 (404 通過、0 失敗)。木は実行のコミットと同じ。
  - glibc の下限 2.34 と `ubuntu:22.04` の土台は、レビューの定期確認 6 で承認された。
  - W12 は、これまでどおり R8 の binutils のない実行で付ける。
