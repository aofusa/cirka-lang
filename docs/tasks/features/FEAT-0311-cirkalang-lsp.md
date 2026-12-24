# FEAT-0311: CirkaLang の Language Server (`cirkalang-lsp` と `cirka lsp`)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0307, FEAT-0310
- 設計: [01-architecture.md](../../design/01-architecture.md), [12-cirkalang.md](../../design/12-cirkalang.md), [cirkalang/lsp.md](../../design/cirkalang/lsp.md) (ADR-200〜209)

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
- [x] エディタ支援 (P2A-S2)
  - `textDocument/hover` (型・多重度・洗練述語・契約)
  - `textDocument/definition`
  - `textDocument/documentSymbol`
  - `textDocument/formatting` (`cirkalang-fmt`)
  - `textDocument/codeAction` (診断の `suggestions` から)
- [x] CLI: `cirka lsp`

## 受け入れ条件

- [x] 不完全な入力・不正な UTF-8・切り詰められたソースでパニックしない
      (根拠: `json.rs` の `invalid_utf8_is_an_error`・`never_panics_on_truncated_or_corrupted_input`、`transport.rs` の
      `truncated_input_is_the_end`、`analysis.rs` の `truncated_sources_do_not_panic`、`server.rs` の
      `invalid_utf8_in_a_document_is_a_parse_error`・`invalid_messages_get_the_standard_errors`・
      `requests_with_positions_inside_a_surrogate_pair_do_not_panic`。P2A-S1 と P2A-S2 のレビューでパニックは見つからなかった)
- [x] stdio 経由の JSON-RPC の自動の統合テストが通る (根拠: `crates/cirka/tests/lsp_stdio.rs` の 8 件。run 51598289086)
- [x] テストを追加し `scripts/ci.sh` が通る (CI で確認する)
      (根拠: P2A-S2 の最後の全ジョブの run 51598289086 (29ccf53)。cargo のテスト 1150 件が成功・失敗 0・無視 4、ハーネス
      2508 件が成功・失敗 0・スキップ 20。CI は `scripts/ci.sh` と同じ段を Docker のイメージで走らせる)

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

### P2A-S2 (2026-12-24)

- 5 つの要求を足した: `hover`・`definition`・`documentSymbol`・`formatting`・`codeAction`。能力は動くものだけを申告する。
  設計は lsp.md §8〜§12、ADR-205〜209。
- 要求は文書の最新の解析 (`Report` と、その `Front`: 構文木・解決済みプログラム・推敲済みプログラム・束縛の型) から答える。
  解析は `publish` が文書ごとに持ち、テキストが変わると捨てる。使うときに元のテキストが今のテキストと同じか確かめる。
- 名前の索引 (`crates/cirkalang-lsp/src/index.rs`) は解決済みプログラムを歩いて作る。局所変数は解決器と同じ規則で範囲を
  保って束縛に結ぶ。名前に読めない場所 (導出された impl など) と結べない使用は答えに入れない。
- hover の型は、推敲済みのプログラムの型を文書の構文の記法で印字する (v2 の `lin`・`erased`・`refined(…)`・`{requires …}`)。
  推敲に失敗した文書ではソースの署名。局所変数の型は、推敲器に足した opt-in の記録
  (`cirkalang_elab::elaborate_recording`、`BinderType`) から。既定では記録せず、推敲の結果・診断は変わらない。
- 整形は `cirkalang-fmt` (v2 だけ)。同じなら `[]`、違えば全体を置き換える 1 つの編集。構文の誤りと legacy は
  RequestFailed (-32803) で、部分の編集は返さない。
- codeAction: 提案のある診断ごとの `quickfix` (Linter の安全な修正は `isPreferred`) と、`cirka lint --fix` と同じ結果の
  `source.fixAll` (回を重ねて解析し直す)。
- `cirkalang-lsp` が `cirkalang-fmt` に依存する (`LSP_DEPS` はすでに許している)。
- テスト: `server.rs`・`features.rs`・`index.rs` の単体テスト、`cirkalang-elab` の記録のテスト、`lsp_stdio.rs` の統合テスト
  (v2 と legacy の hover・definition・documentSymbol、整形が `cirka fmt` と同じ、`source.fixAll` が `cirka lint --fix` と同じ)。
- 確認していないこと: この環境ではビルドできない。コンパイル・clippy・テストは CI の結果を待つ。
- 限り: 中置の構成子パターンの名前と修飾された構成子パターンは索引に入らない。局所変数の型の記録は、束縛の場所が推敲器の
  `push` に渡す場所と同じときだけ使う (違えば書かれた型に落ちる)。
- レビュー 3 回目 (2026-12-24): 推敲できない文書の構成子の hover を、宣言の引数の型とデータ型から作る (引数なし・複数の引数も)。
  `_` と誤りの型の記録は索引に入れない。空の `only` は絞り込みにしない。テスト: 節の頭・演算子の節 (索引に入らない)・構文木のない
  文書の documentSymbol・他のファイルの束縛を記録しないこと・`\r\n` を割らない編集の範囲。
- レビュー 4 回目 (2026-12-24): 構成子の型の fallback で、`C a b;` の形かどうかを、型の範囲が構成子の名前の位置から始まるかで決める
  (以前は型の文字が構成子名で始まるかで決めたので、`C : C …` と書いた型を誤読した)。`origin` が `Source` でないデータ、構成子の範囲の
  文字が構成子名でないもの (trait の辞書・effect) は型を作らない。テスト: 書かれた型 (`C : T`)・関数型の引数の括弧・legacy の構成子。
  文書は、legacy の前置の演算子の節 (`(<+>) x y = …`) も索引に入らないこと、`_`・`<error>` の記録を捨てることを足した。

### P2A-S2 の確認 (CI とレビュー、2026-12-24)

- CI:
  - run 51582993250 (8b8b52d。最初の bless。書式・clippy・単体・misc・cirkalang の段): 最初のコンパイルで通り、cirkalang-lsp 55 件・
    lsp_stdio 8 件・cirkalang-elab 116 件が成功。clippy の 1 件 (`redundant_guards`) をラウンド 2 で、rustfmt の 3 ファイルを 8c87ab1 で直した;
  - run 51588111031 (061eefb。ラウンド 2 の bless): clippy は通った。cirkalang-lsp は 64 件が成功し、1 件 (推敲できない文書の構成子の
    hover に型がない) が落ちた。ラウンド 3 で直した;
  - run 51594238954 (f002922。ラウンド 3 の bless): すべて成功し、期待出力と書式の差分はない。cirkalang-lsp 70 件・lsp_stdio 8 件・
    cirkalang-elab 117 件;
  - 全ジョブの run 51597032046 (5ce1272。lint を先にする CI (FEAT-1037) を取り込んだ後): cargo のテスト 1149 件が成功・失敗 0・無視 4、
    ハーネス 2508 件が成功・失敗 0・スキップ 20;
  - 全ジョブの run 51598289086 (29ccf53、この単位の最後): cargo のテスト 1150 件が成功・失敗 0・無視 4、ハーネス 2508 件が成功・失敗 0・
    スキップ 20。cirkalang-lsp 71 件・lsp_stdio 8 件・cirkalang-elab 117 件。
- レビュー (読むだけ):
  - 最初のレビュー (2 つの観点と反証): blocker と major はなし。minor・low・nit の 11 件をラウンド 2 で直した。2 件は設計として残す
    (`source.fixAll` と `cirka lint --fix` の関係 (lsp.md §11)、クラッシュの後に整形を断ること (§10))。
  - 2 回目 (確認): 11 件とも解消し、パニックや古い範囲もない。残り (テストの不足の minor、low 2 件、nit 2 件) をラウンド 3 で直した。
  - 3 回目 (確認): すべて解消した。low 2 件 (自分の名前で始まる型を書いた構成子・生成された構成子のソースの型) と nit 3 件を
    P2A-S2b (29ccf53) で直した。名前と型が同じ構成子は名前の重複 (E1103) で推敲の前に止まるので、前者は範囲で判定する形に改めた。
  - 4 回目 (確認、主セッション): 29ccf53 の差分を読み、範囲の判定と生成された構成子の除外が正しいこと、テストが既存の補助を使うことを確かめた。
- 受け入れ条件をすべて満たしたので、このチケットを done にする。
