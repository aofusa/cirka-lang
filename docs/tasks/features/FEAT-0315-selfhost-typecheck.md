# FEAT-0315: セルフホストコンパイラの型検査 (Phase 3A-2a)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0314
- 設計: [17-selfhost.md](../../design/17-selfhost.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 2 番目。17-selfhost.md の型の範囲で、名前解決した木を型検査し、型付きの木にする。
まず自分自身の検査に要る範囲を作り、QTT・所有権・依存型は部分集合を段階的に広げる (広げた範囲を設計書に書く)。

## 作業内容

- [x] `typecheck.cirka`: 型の推論と検査・位置付きの診断 (`Types.cirka`・`Typecheck.cirka`、`cirkas check [--types]`)
- [x] 17-selfhost.md の型の節と ADR (§1.3・§5・§9、ADR-323〜ADR-326)

## 受け入れ条件

- [x] 型の正常系と誤りのテストが CI で通り、リーク 0
- [x] `selfhost/` の全ソースがセルフホストの型検査を通る
- [x] `cirka fmt --check` と `cirka lint` が通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-25 (Phase 3A-2a): 型検査を作った。CI での確認はまだ (この単位では何もビルドしていない)。
  - `selfhost/src/Types.cirka` (約 340 行、単体テスト約 70 行): 型の項 `Ty`・メタ変数・出現検査つきの単一化 (解は `Map` に持つ)・型の表示 (メタ変数は現れた順に `?a`, `?b`, …)。
    型の型の名前は `Type` (組込みの名前) と重ならないように `Ty` にした。
  - `selfhost/src/Typecheck.cirka` (約 1,260 行): 型と構築子の宣言 → 署名 → 本体の 3 段。本体は署名に対して双方向に検査し、局所は単一化で推論する。
    定義の終わりに比較の型を決め、解けないメタ変数を誤りにする (ADR-323)。`erased` の規則は ADR-325。降ろす段に渡す表は ADR-324 (`Checked`)。
  - `Resolve.Resolved` にモジュールのパスを足した (型の誤りの位置に要る)。
  - コマンド: `cirkas check [--types] --lib DIR FILE|DIR...` (ADR-326)。`usage_not_built` は `emit-mir` で確かめるようにした。
  - テスト: `check_basic` (`--types` の出力)、誤りの `check_err_{mismatch,occurs,compare,erased,arity,cond,do,undecided}`、`check_lib` (`Std.Process` を含むライブラリ全体)、
    `check_self` (`src/Main.cirka` から全モジュールに届く。valgrind なし)、`check_no_file`。期待する出力はすべて手で書いた。
  - ライブラリの直しは要らなかった (読んだ範囲で、比較はすべて `Int`・`Char`・`String`、`erased` は `Cap` の引数だけ)。自己検査が CI で落ちたら直す。
- 2026-12-25 (2 回目、独立のレビューの指摘): `main` の型の検査 (E1200 と同じ。`main` のない場合は `requireMain` で作るコマンドだけが誤りにする)、
  `Cap` の値は実行時に `()` で `erased` の印だけで消す (ADR-342、ADR-296 を改めた。`erased` の実行時の使用の誤りのテストを足した)、
  仮引数などが同じ名前の型変数を隠す規則、新しいメタ変数を古いものに束縛 (鎖を短くする)、内部の誤りの終了コード 3、再帰の深さの限度を §8.1 に書いた。
  テスト: `check_cap_values`、`check_err_{erased_field,erased_arg,erased_partial,main_type,main_param,shadow_tvar}`、`Types`・`Diag` の単体テスト。
- 後の改善: `ConInfo` には型から構築子の一覧を引く表がない (網羅性の検査は構築子の表を走査することになる)。FEAT-0316 で要れば足す。
- 残り: CI での確認 (自己検査・出力の一致・`cirka fmt --check` と `cirka lint`)。網羅性の検査は FEAT-0316。
- CI: 候補 5 の全体の実行 (run 51879224758、2026-12-26) で、apps の段 (selfhost の項目すべて、`cirka fmt --check`・`cirka lint` を含む) とセルフホストの判定役のテストが通った。セルフホスト全体を `-O2` でビルドした実行 (run 51868715241) で、Stage 1 が共通のテストをStage 0 と同じ出力・終了コードで動かし (リーク 0)、ブートストラップが固定点に達した。
