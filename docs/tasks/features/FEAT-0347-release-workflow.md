# FEAT-0347: Release のワークフロー (OS ごとの `cirka` のアーカイブと SHA-256)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345, ドライバの単位 D1・D2・D3・実機の確認 D4 (起票後に番号を書く)
- 設計: [23-distribution.md](../../design/23-distribution.md) §8・§10 (ADR-405・406・408)

## 概要

`cirkalang-v0.0.N` と `cirkalang-v0.1.N` のタグの push で、linux x86_64・windows x86_64・macos arm64・macos x86_64 の `cirka` のアーカイブ (標準ライブラリ・ランタイム・clang と lld・ライセンス・例題を含む) と、それぞれの SHA-256 を作り、公開の前の検査を通ったものだけを GitHub の Release に付ける。`cirka`・標準ライブラリ・ランタイムは FEAT-0348 のイメージと同じ 1 回のビルドから取る。**この実装は公開しない。公開はレビューとタグのあとに所有者が許したときだけ** (下の「公開」)。

## 作業内容

- [ ] `.github/workflows/release.yml` (`plan`・`products`・`archives`・`image-build` への受け渡し・`scan`・`test`・`publish-release`)。`workflow_dispatch` (公開しない) も
- [ ] `dist/pins.toml` (llvm-mingw のリリース・xwin・Open SDK (リリース `c5f472a`・コミット・`MacOSX11.3-open-sdk-c5f472a.tar.xz` の URL・バイト数・SHA-256 `a9b04233…e038`)・取得するファイルの URL・バイト数・SHA-256)、`dist/manifest.txt` (許すパス)、`dist/open-sdk.files.sha256` (配布物の木のパスと SHA-256。D4 が作る)
- [ ] `scripts/dist-archive.sh` (アーカイブの組み立て、LLVM の道具の取り出し、SHA-256 と `SHA256SUMS`)
- [ ] Open SDK の組み込み (固定した配布物の SHA-256 の確認・展開・`lib/cirka/sysroot/macos/`)、`share/licenses/open-sdk/` (SDK の `usr/share/licenses/open-sdk/` とリポジトリの `LICENSE`) と `SOURCE-OFFER.txt` (リポジトリのコミット・`data/manifests/` の固定・LLVM と Swift と xz のタグ。配布を続ける間と最後の配布から 12 か月、入手先が使えることの確認)
- [ ] `scripts/dist-scan.py` (許す一覧・入れないファイル・ローカルのパスとホストの情報・Microsoft と Apple のファイル (名前とハッシュ。Open SDK の一覧を先に許し、一覧にないものだけをハッシュで拒む)・秘密の形・ライセンス文)
- [ ] ライセンス文の収集 (`share/licenses/`)、README、例題
- [ ] 版の確認 (タグ・`Cargo.toml`・`CHANGELOG.md`・`cirka --version`)
- [ ] 試験 (`misc`): `plan` の入出力、アーカイブの配置、スキャンの失敗の例、ワークフローの権限と固定の検査

## 受け入れ条件

- [ ] `plan` が、`cirkalang-v0.0.3`・`cirkalang-v0.1.1` を通し、`cirkalang-v1.0.0`・`cirkalang-v0.0.x`・版が `Cargo.toml` や `CHANGELOG.md` と違うタグを拒む (試験)
- [ ] `release.yml` の権限が、全体で `contents: read`、`contents: write` は `publish-release` の 1 ジョブだけであり、`packages: write` を持つのは FEAT-0348 の公開のジョブだけである (試験が YAML を読んで確かめる)
- [ ] `release.yml` の `uses:` がすべて 40 桁の SHA で固定され、`actions/checkout`・`actions/upload-artifact`・`actions/download-artifact` 以外がない (試験)
- [ ] 公開の 2 つのジョブが `scan`・`test` に依存し、環境 `release` を指し、`push` のタグのときだけ動く。`workflow_dispatch` は何も公開しない (試験)
- [ ] 4 つのアーカイブが `cirka-<版>-<os>-<arch>.{tar.xz,zip}` の名前と、23 §8.2 の配置で作られ、各 `.sha256` と `SHA256SUMS` が `sha256sum -c` で通る (`workflow_dispatch` の実行と配置の試験)
- [ ] 展開した Linux のアーカイブで、環境変数なしに hello と例題がビルドでき、実行できる
- [ ] 展開した macOS・Windows のアーカイブで、環境変数なしに、`cirka --version` と `--emit=llvm` が動く (hosted のランナーまたは今の遠隔の手順。CI の条件にしない)
- [ ] `dist-scan.py` が、`.env`・`/home/<名前>`・Microsoft の `libcmt.lib` 相当・Apple の SDK のファイル (Open SDK の一覧にないもの。一覧と同じ名前でハッシュが違うもの。Apple の SDK と同じバイト列で一覧にないもの)・許す一覧にないファイル・ライセンス文の不足を入れたダミーの木を拒み、Open SDK の木そのものと正しい木を通す (試験。Apple の SDK のファイルの代わりに、試験が作るダミーを使う)
- [ ] Open SDK の組み込みで、固定した SHA-256 と違う配布物を拒み、`SOURCE-OFFER.txt` とライセンス文が欠けた木を `dist-scan.py` が拒む (試験)
- [ ] CI が取った Microsoft の SDK のファイルが、アーカイブ・成果物・公開するキャッシュのどれにも入らない (ハッシュの検査と、`--cache-to` を使わないことの試験)
- [ ] アーカイブの大きさと、LLVM の道具の一覧 (ELF・Mach-O・COFF の `lld`・`clang --print-targets`) が記録されている (23 §14 の要確認)
- [ ] テストを追加し `scripts/ci.sh` が通る

## 公開 (このチケットの完了の条件ではない。レビューのあと、所有者の許可が要る)

- [ ] 環境 `release` の承認者・GHCR の設定を所有者が行った
- [ ] FEAT-0347・FEAT-0348 のレビューが通った
- [ ] 所有者が許したタグを push した (タグは AGENTS.md の運用に従い、`v0.1.N` 以降は所有者の承認)
- [ ] 環境 `release` を承認し、Release ができ、SHA-256 を取り直して確かめた

## メモ

- Release を作ることは、これまでの運用 (タグだけ) と違う。所有者の 2026-12-28 の指示による。歯止めは環境 `release` の承認。
- 「不明」の条文 (23 §14 の 1〜8) は、公開の前に所有者が確かめる。特に APSL 2.0 の義務 (7) と、Open SDK の言明の確認 (6) は、D4 の結果とともに報告する。
