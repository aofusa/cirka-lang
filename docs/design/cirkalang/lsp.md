# CirkaLang の Language Server (`cirkalang-lsp`・`cirka lsp`)

- チケット: FEAT-0311 (Phase 2A の Lane C。P2A-S1 が基盤と診断、P2A-S2 がエディタ支援)
- 設計判断: ADR-200〜204 ([00-overview.md](../00-overview.md))
- 位置づけ: [01-architecture.md](../01-architecture.md) のクレート `cirkalang-lsp` と CLI `cirka lsp`

エディタから CirkaLang の診断を見られるように、Language Server Protocol (LSP) のサーバを用意する。
P2A-S1 では、通信の基盤・ライフサイクル・文書の同期・診断の配信を作る。ホバー・定義へのジャンプ・文書の記号・整形・
コードアクションは P2A-S2 で加える。

## 1. 位置

- クレート `crates/cirkalang-lsp` は、フロントエンド (`cirka-diagnostics`・`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-elab`・
  `cirkalang-check`)・`cirkalang-lint` (と P2A-S2 で使う `cirkalang-fmt`) だけに依存する。外部クレートは使わない。
  `tests/workspace.rs` の `LSP_DEPS` で確かめる。これを使ってよいのは `cirka` だけ。
- 文書がどこから import を読むか (パッケージ・`cirka.toml`・ライブラリ) は `cirka` にしか分からない (`cirka` の `package`・`fmt`)。
  `cirkalang-lsp` は `cirka` に依存できないので、口 `Host` (文書のパスから `Project` を作る) と `Project` (構文と、import の
  `Loader`) を定め、`cirka lsp` (`crates/cirka/src/lsp.rs`) が `cirka lint` と同じ読み方で実装する。
  - 文書は近くの `cirka.toml` の構文 (なければ `Syntax::DEFAULT`) で読み、import はそのパッケージ (なければモジュールの
    ディレクトリ) とライブラリから読む。ライブラリ (`lib/cirkalang`) のファイルは `LIBRARY_SYNTAX` で、ライブラリだけを根に読む。
  - ファイルでない文書 (`untitled:` など) は、カレントディレクトリから読む。
  - import 先は、エディタで開いていても、ディスクの内容を読む (開いた文書の未保存の内容は、その文書自身にだけ使う)。

## 2. 通信

- stdin と stdout の上の JSON-RPC 2.0。各メッセージは LSP の基本プロトコルの枠 (`Content-Length: N` と空行、続いて N バイト)。
  - ヘッダの欄名は大文字小文字を区別しない。`Content-Type` などほかの欄は読み飛ばす。行末は `\r\n` (`\n` も受ける)。
  - ヘッダの 1 行は最大 8 KiB、内容は最大 64 MiB。超える内容は読み捨てて記録する。`Content-Length` のないヘッダも記録して次へ進む。
  - 入力の途中で終わったら、入力の終わりとして扱う。
- JSON は自前で読み書きする (`json`)。値の型・パーサ・ライタ。
  - パーサはバイト列を読み、どの入力でもパニックしない。不正な UTF-8 (文字列の中も外も) は構文の誤り。入れ子の深さ (128) と大きさ
    (64 MiB) を制限し、スタックとメモリを使い切らない。孤立したサロゲートの `\u` は U+FFFD にする。
  - 数は書かれたテキストのまま持つ。id をクライアントの書いたとおりに返すため。
  - ライタの文字列のエスケープは `cirka-diagnostics` の `json::escape_into` を使う (`--error-format=json` と同じ)。
- 標準出力にはメッセージだけを書く。記録 (無視した通知、読めないヘッダ) と内部の誤りの報告は標準エラーに書く。

## 3. メッセージ

| メッセージ | 種類 | 扱い |
|------------|------|------|
| `initialize` | 要求 | 能力を返す: `positionEncoding: "utf-16"`、`textDocumentSync: {openClose: true, change: 1 (Full), save: {includeText: false}}`、`serverInfo` |
| `initialized` | 通知 | 何もしない |
| `shutdown` | 要求 | `null` を返し、以後の要求は `InvalidRequest` |
| `exit` | 通知 | 終了する。終了コードは `shutdown` の後なら 0、前なら 1 (入力が終わったときも同じ) |
| `textDocument/didOpen` | 通知 | 文書をメモリに置き、診断を配信する |
| `textDocument/didChange` | 通知 | 全体の置き換え (Full)。範囲つきの変更が来ても、その範囲を置き換える。すべて当てはまるか、何も変えない |
| `textDocument/didSave` | 通知 | 検査まで含めて診断を配信する (§4)。テキストが付いていればそれを使う |
| `textDocument/didClose` | 通知 | 文書を捨て、空の診断を配信する |
| `$/cancelRequest` など `$/` の通知 | 通知 | 無視する |

誤りの応答のコード:

| コード | 名前 | いつ |
|--------|------|------|
| -32700 | ParseError | 内容が JSON でない (不正な UTF-8 を含む)。id は `null` |
| -32600 | InvalidRequest | オブジェクトでない、`jsonrpc` が `"2.0"` でない、`method` がない・文字列でない、id が数・文字列でない、`initialize` が 2 回目、`shutdown` の後の要求 |
| -32601 | MethodNotFound | 知らない要求 |
| -32602 | InvalidParams | `initialize` の `params` がオブジェクトでない |
| -32002 | ServerNotInitialized | `initialize` の前の要求 |

- 通知には応答しない。`initialize` の前と `shutdown` の後の通知は (`exit` を除き) 捨てる。知らない通知、引数の型の誤った通知、
  開いていない文書への `didChange`・`didSave`・`didClose` は、記録して無視する。
- クライアントからの応答 (`result` か `error` を持ち `method` を持たない) は無視する (サーバは要求を送らない)。

## 4. 診断

- 診断はフロントエンドの段の順に出す。最初に誤りを出した段の誤り (とその段の警告) を出し、それより後の段は走らせない。
  誤りがなければ、コンパイラの警告と Linter の警告を出す。読み方は `cirka lint` と同じ (Prelude とソース内のテストを含めて名前解決する)。
  1. 構文解析と名前解決 (`cirkalang-resolve`)
  2. 推敲 (`cirkalang-elab`)
  3. 検査 (`cirkalang-check`: 全域性・洗練型・契約。`--contracts=verify` と同じ) — 保存したときだけ
  4. Linter (`cirkalang-lint`、既定の水準)
- **検査は `didSave` のときだけ走らせる。** 検査は Z3 を外部のプロセスとして呼ぶことがあり (洗練型と、`decreasing` の尺度)、
  キーを打つたびに走らせるには重い。開いたときと編集のときは 1・2・4 だけを走らせ、外部のプログラムを呼ばない。
  そのため、編集すると検査の診断は消え、次の保存で戻る。検査する義務は文書自身のものだけで、import したモジュールの義務は
  信頼する (`cirka check` がライブラリの義務を信頼するのと同じ)。
- 診断の位置は主なラベル (なければ最初のラベル) の範囲。それが別のファイル (import したモジュール) にあるか、ラベルがない
  診断は、文書の先頭 (0:0) に置き、メッセージの先頭に `ファイル:行:列: ` を付ける。ほかのラベルは `relatedInformation` に入れる
  (別のファイルのものはその `file:` URI で)。
- メッセージは診断の本文に、`note: …` と `help: …` の行を続けたもの。`severity` は誤りと内部の誤りが 1、警告が 2、注記が 3。
  `code` は診断のコード (`E1101`・`W1402` など)、`source` は `cirka`。
- 診断の配信には、文書の版 (`version`) を付ける。
- 文書は解析のたびに新しい `SourceMap` で最初から読む (キャッシュしない)。モジュールのキャッシュは FEAT-0309 で扱う。

## 5. 位置の符号化

- LSP の位置は、行 (0 から) と行の中の文字位置 (0 から) で、文字位置は既定で UTF-16 のコード単位で数える。サーバは
  `positionEncoding` に `utf-16` だけを申告する (クライアントが申し出た符号化を問わない。`utf-16` は LSP で必須)。
- コンパイラの `Span` は UTF-8 のバイトの位置なので、`LineIndex` で行頭を覚えて変換する。
  - `あ` は 3 バイトで 1 単位、`𝄞` は 4 バイトで 2 単位。
  - 行末は LSP と同じく `\n`・`\r\n`・単独の `\r`。
  - バイトの位置が文字の途中なら、その文字の先頭にする。位置が行の終わりを越えたら行の終わり (行末の前)、最後の行を越えたら
    テキストの終わり、サロゲートの対の間なら対の先頭にする。どの入力でもパニックしない。
- 文書の URI は `file:` ならパスに直す (`%XX` を復号し、`localhost` 以外のホストと不正な UTF-8 はファイルでない文書とする)。
  パスから URI へは、RFC 3986 の非予約文字と `/` のほかを `%XX` にする。

## 6. スレッドと頑健さ

- 1 本のスレッドで、メッセージを読み、処理し、応答を書く (順序が保たれる)。解析は要求ごとに同期で行う。
- `cirka lsp` はコンパイラと同じく 512 MiB のスタックのスレッドで走り、`stack::set_budget` で予算を宣言する。深い入れ子は
  パニックでなく診断になる (BUG-0070)。
- 不完全な入力・切り詰めたソース・不正な UTF-8・知らないメソッド・誤った型の引数・順序の誤ったメッセージ (開く前の
  `didChange` など) でパニックしない。フロントエンドのパニック (内部の誤り) はプロセスを止めるので、内部の誤りとして
  標準エラーに報告される (開発のビルドは `panic = "abort"`)。
- クライアントに書けなくなったら (パイプが閉じた)、終了コード 1 で終わる。

## 7. テスト

- 単体テスト (`crates/cirkalang-lsp`): JSON の読み書き (不正な入力・切り詰め・1 バイトの破壊・深さと大きさの制限)、枠の読み書き
  (欄・大文字小文字・長すぎる行と内容・途中の終わり)、位置の変換 (非 ASCII・行末の種類・範囲外)、URI、ライフサイクルと誤りのコード、
  診断の配信 (UTF-16 の範囲・版・修正で空になる・閉じると空)、範囲つきの変更、誤った通知、切り詰めたソースのすべての接頭辞。
- 統合テスト (`crates/cirka/tests/lsp_stdio.rs`): `cirka lsp` を起動し、枠付きのメッセージを stdin に送る。`initialize`・誤りのある
  ファイルの `didOpen` と E1101 の範囲 (UTF-16)・修正する `didChange` で診断が空になること・`shutdown` と `exit` の終了コード。
  壊れた入力を混ぜても応答が続き、標準出力がメッセージだけであること。
