# FEAT-0337: Phase 5 の節 (11-roadmap.md) と 2D のゲームの設計書 (`22-games-2d.md`) (Phase 5A U0)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0335, FEAT-0336
- 設計: [22-games-2d.md](../../design/22-games-2d.md) (ADR-390〜395)

## 概要

Phase 5A (2D の GUI ゲーム 7 種) の設計を書く。ロードマップに Phase 5 の節を足し、設計書 `22-games-2d.md` と ADR-390〜395、チケット FEAT-0337〜0345 を作る。BUG-0334 の測るプログラムの条件を直す。実装の前にレビューする。文書だけで、コードは変えない。

## 作業内容

- [x] `docs/design/22-games-2d.md` を書く (目的と範囲・置き場・層の分け・`Game.*` の各部品・`Game.Step`・場面と描画・素材・試験・7 つのゲーム・OS と Windows の条件・単位と順番・未決)
- [x] `docs/design/11-roadmap.md` に Phase 5 の節を足す (5A の概要とチケット、5B 以降は名前と順番だけ、Phase 6 は名前だけ)
- [x] `docs/design/00-overview.md` に ADR-390〜395 を足す
- [x] `docs/design/18-apps.md` §1 に、GUI 版の置き場と設計書への案内を足す
- [x] チケット FEAT-0337〜0345 を作る (FEAT-0338 は U1a と U1b の 2 つの群)
- [x] BUG-0334 の「測るもの」を、プログラム A〜D と、熱い部分が `@cirka.xargs` を通ることの確認で直す

## 受け入れ条件

- [x] 22 の内容が、承認された計画と、レビューの決定 (単位の順番・置き場・文字と絵の方針・Windows の完了の条件・実装 1 体) と合っている
- [x] `Game.Step` の 2 つの性質と入力の端の扱いが書かれている
- [x] 場面の単体の試験が、設計書の試験の節と、すべてのゲームのチケットにある
- [x] 既存の作品の名前が、どの文書・チケット・コミットの文にもない
- [x] 既存の API は `lib/cirkalang/gui/`・`lib/cirkalang/vulkan/` にあるものだけを挙げ、新しいものに「新規」と付けている
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-28: 文書だけ。`tasks.md` の一覧は主のセッションが更新する。
- 文書を読む試験は `tests/remote_script.rs` の `repository_files_name_no_host_or_path` だけで、対象は 15 と FEAT-0052 (この単位は触らない)。ホストの名前・IP・パスを書かないという同じ規則を守った。
- 2026-12-28: レビュー (Antigravity の代わりのセッション) の合格。直しは 0901d7f3 (経過の上限を性質 3 に、合図は刻みごと、`PerFrame` と `Fixed` の刻みの決め方)。BUG-0333 の直しと一緒に、全体の実行で確かめて main に入れる。
