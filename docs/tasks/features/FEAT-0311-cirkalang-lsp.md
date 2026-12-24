# FEAT-0311: CirkaLang の Language Server (`cirkalang-lsp` と `cirka lsp`)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0307, FEAT-0310
- 設計: [01-architecture.md](../../design/01-architecture.md), [12-cirkalang.md](../../design/12-cirkalang.md), [cirkalang/lsp.md](../../design/cirkalang/lsp.md) (ADR-200〜204)

## 概要

エディタから CirkaLang の診断・型の表示・定義へのジャンプ・整形・修正を使えるように、Language Server Protocol のサーバを用意する。
リント (FEAT-0310) の修正案は、コードアクションとして出す。

追加の要求 (Antigravity、2026-12-20) による。Phase 2A の Lane C。

## 作業内容

- [x] クレート `crates/cirkalang-lsp` を作る
  - 使ってよいのはフロントエンドのクレートと `cirkalang-fmt`・`cirkalang-lint`。共通基盤のクレートは LSP に依存しない
  - `tests/workspace.rs` の `dependency_direction` に `LSP_DEPS` を追加し、`01-architecture.md` を更新する
  - JSON-RPC 2.0 を stdio 上で、`cirka-diagnostics` の JSON の基盤を使って自前で実装する。外部クレートは使わない
- [x] 基盤と診断 (P2A-S1)
  - `initialize` / `initialized` / `shutdown` / `exit`
  - `textDocument/didOpen` / `didChange` / `didSave` / `didClose`
  - `textDocument/publishDiagnostics` (構文・名前解決・型・検証・リントの診断をまとめる)
- [ ] エディタ支援 (P2A-S2)
  - `textDocument/hover` (型・多重度・洗練述語・契約)
  - `textDocument/definition`
  - `textDocument/documentSymbol`
  - `textDocument/formatting` (`cirkalang-fmt`)
  - `textDocument/codeAction` (診断の `suggestions` から)
- [x] CLI: `cirka lsp`

## 受け入れ条件

- [ ] 不完全な入力・不正な UTF-8・切り詰められたソースでパニックしない
- [ ] stdio 経由の JSON-RPC の自動の統合テストが通る
- [ ] テストを追加し `scripts/ci.sh` が通る (CI で確認する)

## メモ

Phase 2A Lane C。FEAT-0310 のリントが入ってから、診断とコードアクションに接続する。

### P2A-S1 (2026-12-24)

- クレート `cirkalang-lsp` を作った。`json` (値・パーサ・ライタ)、`transport` (`Content-Length` の枠)、`position` (バイトの位置と
  UTF-16 の位置、`file:` URI)、`analysis` (文書の診断)、`server` (JSON-RPC 2.0 とライフサイクル)。外部クレートは使わない。
- 文書の読み方は口 `Host`/`Project` で受け取り、`cirka lsp` (`crates/cirka/src/lsp.rs`) が `cirka lint` と同じ読み方で実装した
  (ADR-200)。
- `tests/workspace.rs` に `LSP_DEPS` と `FMT_USERS` を足した。P2A-S2 の整形のため、`cirkalang-lsp` は `cirkalang-fmt` に
  依存してよい (まだ依存していない)。
- 診断は段の順で、検査 (全域性・洗練型・契約。Z3 を呼びうる) は `didSave` のときだけ走らせる (ADR-203)。位置は UTF-16 だけを
  申告する (ADR-204)。
- テスト: 単体テスト (JSON・枠・位置・URI・ライフサイクル・診断・切り詰めたソースのすべての接頭辞) と、`cirka lsp` を起動する
  統合テスト `crates/cirka/tests/lsp_stdio.rs` (E1101 の UTF-16 の範囲、修正で空、壊れた入力、終了コード)。
- 受け入れ条件の 3 つは、CI でテストが通ってから印を付ける。
- 残り (P2A-S2): hover・definition・documentSymbol・formatting・codeAction。

### P2A-S1 のレビューの修正 (2026-12-24)

- 検査が保存のときだけで、編集すると全域性の誤りが消えていた。`cirkalang-check` に `check_without_solver` を足し
  (`--contracts=off` の検査で、Z3 に問う尺度の減少は示せるとみなす。`--contracts=off` でも尺度は Z3 を呼ぶため)、編集のたびに
  走らせる。完全な検査は `didOpen` と `didSave` で走らせ、その検証の診断は、変わらない先頭の中にあるものだけ編集の後も残す
  (ADR-203 を改めた)。検査に誤りがあれば Linter を走らせない。
- 枠: 長さの使えないヘッダの後で同期を失っていた。各行の最後の `content-length:` を読む。
- フロントエンドのパニックで起動し直しが繰り返されないよう、クラッシュの目印を置く (lsp.md §6)。
- テストを足した: 段ごとの検査、検証の診断の保持、目印、壊れたヘッダの後の同期、両方の構文の切り詰めたプログラム、文書の
  不正な UTF-8、統合テストの `didSave`・`didClose`・`version`。

### P2A-S1 の確認の修正 (2026-12-24)

- 枠: `content-length` を部分文字列で探していたため、`X-Content-Length: 99` を長さとして読み、次のメッセージを食べていた。
  名前は行の先頭か欄名に使えない文字の後にあるときだけ数え、コロンの前の空白をまた許す (lsp.md §2)。
- 目印のディレクトリが共有の `/tmp` の下で、ほかの利用者がシンボリックリンクを置けば利用者のファイルを上書きできた。
  `$XDG_RUNTIME_DIR` (なければキャッシュのディレクトリ) の下にモード 0700 で作り、新しいファイルを rename して置く。
- 目印の名前にプロセス ID を入れ、起動時は止まったサーバの目印だけを読む。止められたサーバの目印もあるので、診断は
  「前回は解析が終わらなかった」と述べる (lsp.md §6)。

### P2A-S1 の 2 回目の確認の修正 (2026-12-24、主セッション)

- 枠: ほかの欄の値に書いた名前 (`X-Note: see Content-Length: 99`) を長さとして読んでいた。欄名で始まる行はその 1 つの欄とし、
  行の途中を探すのは、内容が次のヘッダの行に流れ込んだときの同期のためだけにする (12d9df2。lsp.md §2)。
- 目印の候補のディレクトリを使わなかったとき、標準エラーに 1 行で記録する (lsp.md §6)。

### P2A-S1 の確認 (CI とレビュー、2026-12-24)

- CI:
  - run 51563578496 (03023dd。書式・clippy・単体): 最初のコンパイルで通り、clippy も通った。cirkalang-lsp 30 件・lsp_stdio 3 件;
  - run 51567636762 (b9b8c31。ラウンド 2。cirkalang の段も): すべて成功し、期待出力の差分はない。cirkalang-lsp 37 件・
    lsp_stdio 3 件・cirkalang-check 27 件;
  - run 51571871581 (146135c。ラウンド 3): 単体と misc は成功した (cirkalang-lsp 41 件・lsp_stdio 3 件)。clippy の 1 件
    (`cloned_ref_to_slice_refs`) を 12d9df2 で直した;
  - 全ジョブの run 51574504231 (12d9df2): テストの 12 ジョブがすべて成功した。cargo のテスト 1113 件が成功・失敗 0・無視 4、
    ハーネス 2508 件が成功・失敗 0・スキップ 20。rustfmt の 1 か所を cee2cca で直した;
  - 全ジョブの run 51579552911 (cee2cca、この単位の最後): cargo のテスト 1113 件が成功・失敗 0・無視 4、ハーネス
    2508 件が成功・失敗 0・スキップ 20。
- レビュー (読むだけ):
  - 最初のレビュー (2 つの観点と反証):
    - major 1 件: 検査が保存のときだけで、編集で消えた;
    - minor: 枠の同期・`panic=abort` の下での ICE の閉じ込め・検査の誤りの後の Linter・stdio の保存と閉じる;
    - nit 1 件: 構成の表の行。
  - 2 回目 (確認): medium 1 件 (共有の `/tmp` の目印へのシンボリックリンク) と low 3 件 (`X-Content-Length` の部分一致と
    コロンの前の空白・共有の目印・止められたサーバの誤ったクラッシュ)。
  - 3 回目 (確認): low 2 件 (ほかの欄の値の中の名前・使えない目印のディレクトリを黙る)。主セッションが 12d9df2 で直した。
  - 4 回目 (確認): 2 件とも解消した。副作用は nit 2 件で、残す:
    - `12:Content-Length: 5` を長さにしない (コロンで終わる内容が流れ込んだときだけ);
    - 同じ行の重複を不正な長さとする。
- 受け入れ条件の印は P2A-S2 の後に付ける。hover などの要求も、パニックしないこととテストの条件に含まれるため。
