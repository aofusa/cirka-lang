# CirkaLang の Language Server (`cirkalang-lsp`・`cirka lsp`)

- チケット: FEAT-0311 (Phase 2A の Lane C。P2A-S1 が基盤と診断、P2A-S2 がエディタ支援)
- 設計判断: ADR-200〜209 ([00-overview.md](../00-overview.md))
- 位置づけ: [01-architecture.md](../01-architecture.md) のクレート `cirkalang-lsp` と CLI `cirka lsp`

エディタから CirkaLang の診断を見られるように、Language Server Protocol (LSP) のサーバを用意する。
P2A-S1 では、通信の基盤・ライフサイクル・文書の同期・診断の配信を作った。P2A-S2 では、ホバー・定義へのジャンプ・
文書の記号・整形・コードアクションを加える (§8〜§12)。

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
  - 欄名 (token の文字の列。コロンとの間に空白を許す) で始まる行は、その 1 つの欄として読む。名前が `Content-Length`
    (大文字小文字を問わない) ならコロンの後を長さとし、ほかの欄なら、値に `Content-Length:` と書いてあっても長さにしない
    (`X-Note: see Content-Length: 99`)。
  - 欄名で始まらない行では、最後の `content-length` (大文字小文字を問わない。コロンの前の空白を許す) のコロンの後を長さとして
    読む。この名前は、欄名の始まりにあるときだけ数える: 行の先頭 (前の空白を許す) か、欄名に使えない文字 (RFC 7230 の token の
    文字、つまり英数字と ``!#$%&'*+-.^_`|~`` 以外) の後。長さの使えないヘッダの後の内容は次のヘッダの行につながって読まれる
    (`{}Content-Length: 75` のように) が、その行の `Content-Length:` で次のメッセージを見つけ、同期を取り戻す。
    `X-Content-Length` のような別の欄は長さにしない。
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
| `initialize` | 要求 | 能力を返す: `positionEncoding: "utf-16"`、`textDocumentSync: {openClose: true, change: 1 (Full), save: {includeText: false}}`、`hoverProvider`・`definitionProvider`・`documentSymbolProvider`・`documentFormattingProvider` (すべて `true`)、`codeActionProvider: {codeActionKinds: ["quickfix", "source.fixAll"]}`、`serverInfo`。動くものだけを申告する |
| `initialized` | 通知 | 何もしない |
| `shutdown` | 要求 | `null` を返し、以後の要求は `InvalidRequest` |
| `exit` | 通知 | 終了する。終了コードは `shutdown` の後なら 0、前なら 1 (入力が終わったときも同じ) |
| `textDocument/didOpen` | 通知 | 文書をメモリに置き、完全な検査まで含めて診断を配信する (§4) |
| `textDocument/didChange` | 通知 | 全体の置き換え (Full)。範囲つきの変更が来ても、その範囲を置き換える。すべて当てはまるか、何も変えない |
| `textDocument/didSave` | 通知 | 完全な検査まで含めて診断を配信する (§4)。テキストが付いていればそれを使う |
| `textDocument/didClose` | 通知 | 文書を捨て、空の診断を配信する |
| `$/cancelRequest` など `$/` の通知 | 通知 | 無視する |
| `textDocument/hover` | 要求 | 名前の型・署名を返す (§8) |
| `textDocument/definition` | 要求 | 名前の定義の場所を返す (§8) |
| `textDocument/documentSymbol` | 要求 | 宣言の木を返す (§9) |
| `textDocument/formatting` | 要求 | `cirkalang-fmt` で整形する (§10) |
| `textDocument/codeAction` | 要求 | 診断の提案から修正を返す (§11) |

誤りの応答のコード:

| コード | 名前 | いつ |
|--------|------|------|
| -32700 | ParseError | 内容が JSON でない (不正な UTF-8 を含む)。id は `null` |
| -32600 | InvalidRequest | オブジェクトでない、`jsonrpc` が `"2.0"` でない、`method` がない・文字列でない、id が数・文字列でない、`initialize` が 2 回目、`shutdown` の後の要求 |
| -32601 | MethodNotFound | 知らない要求 |
| -32602 | InvalidParams | `initialize` の `params` がオブジェクトでない。エディタの要求で、開いていない文書・位置や範囲のない `params` (§8) |
| -32002 | ServerNotInitialized | `initialize` の前の要求 |
| -32803 | RequestFailed | 整形できない文書の `textDocument/formatting` (§10) |

- 通知には応答しない。`initialize` の前と `shutdown` の後の通知は (`exit` を除き) 捨てる。知らない通知、引数の型の誤った通知、
  開いていない文書への `didChange`・`didSave`・`didClose` は、記録して無視する。
- クライアントからの応答 (`result` か `error` を持ち `method` を持たない) は無視する (サーバは要求を送らない)。

## 4. 診断

- 診断はフロントエンドの段の順に出す。最初に誤りを出した段の誤り (とその段の警告) を出し、それより後の段は走らせない。
  誤りがなければ、コンパイラの警告と Linter の警告を出す。読み方は `cirka lint` と同じ (Prelude とソース内のテストを含めて名前解決する)。
  1. 構文解析と名前解決 (`cirkalang-resolve`)
  2. 推敲 (`cirkalang-elab`)
  3. 検査 (`cirkalang-check`)
  4. Linter (`cirkalang-lint`、既定の水準)
- 検査は 2 つに分ける。
  - **ソルバのいらない検査** (`check_without_solver`) は、編集のたびに走らせる。全域性 (構造的な再帰・size-change)、
    型や証明や消去された値の中で使う関数の全域性などで、洗練型と契約は検査しない (`--contracts=off`)。Z3 は呼ばない。
    `--contracts=off` でも、全域性の検査は尺度 (`decreasing`、または `Int`・`Nat` の引数) の減少を Z3 に問うので、
    その部分は「Z3 なら示せるかもしれない」ものを停止するとみなす (誤りを出さない)。Z3 が決めることは完全な検査に任せる。
  - **完全な検査** (`--contracts=verify` と同じ。洗練型・契約と、Z3 が決める停止性) は、`didOpen` と `didSave` のときに走らせる。
    完全な検査の診断のうち、ソルバのいらない検査が出さないもの (検証の診断) を、文書ごとに覚えておく。
- 編集 (`didChange`) のときは、覚えた検証の診断を、位置がまだ正しいものだけ残して配信する。全体の置き換えなので、前のテキストと
  新しいテキストの共通の先頭の長さを求め、文書の中のラベルの範囲がすべてその中にある診断だけを残す。ほかは次の保存まで出さない
  (変わらない末尾の診断を行のずれだけ動かして残すことは、しない)。
- 検査する義務は文書自身のものだけで、import したモジュールの義務は信頼する (`cirka check` がライブラリの義務を信頼するのと同じ)。
- 検査に誤りがあれば Linter は走らせない (最初に誤りを出した段で止める)。ただし、編集のときに残した検証の診断は、その編集での
  Linter を止めない (Linter は今のテキストの段の結果だけで決める)。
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
  `didChange` など) でパニックしない。
- フロントエンドと Linter のパニック (内部の誤り) は、内部の誤りとして標準エラーに報告され、プロセスを止める (どちらの
  プロファイルも `panic = "abort"`)。クライアントはサーバを起動し直して同じテキストを送るので、同じパニックを繰り返し、
  クライアントがあきらめるまで続く。これを防ぐため、**クラッシュの目印** を置く (`crash`)。
  - 解析の前に、文書の URI とテキストのハッシュ (64 ビットの FNV-1a) を目印のファイルに書き、解析の後に消す。パニックの
    フックと違い、スタックのあふれで止まったときも目印は残る。
  - 目印のファイル名にはサーバのプロセス ID を入れる (`analysis-in-progress-<pid>`)。同じワークスペースで 2 つのサーバが
    動いても、互いの目印を取らない。
  - 目印のディレクトリは `Host` が決める。`cirka lsp` では `$XDG_RUNTIME_DIR/cirka-lsp/<ハッシュ>`、その変数がなければ
    `$XDG_CACHE_HOME/cirka-lsp/<ハッシュ>`、それもなければ `$HOME/.cache/cirka-lsp/<ハッシュ>` (ハッシュはワークスペース、
    つまりサーバを起動したディレクトリの)。空か絶対パスでない値は、ない変数とみなす (XDG の規則)。`/tmp` のような共有の
    ディレクトリは使わない: ほかの利用者が先に作り、目印の名前に利用者のファイルへのシンボリックリンクを置けるため。これらは OS の
    標準の変数で、プロジェクトの設定ではないので `.env` には置かない。テストでは変数を関数の引数で渡し、実際の環境に触れない。
  - ディレクトリはモード 0700 で作る (`DirBuilderExt`)。サーバは、それがシンボリックリンクでないディレクトリで、ほかの利用者が
    読み書きできないことを確かめてから使う。使えるディレクトリがなければ、目印なしで動く。候補のディレクトリを確かめて使わな
    かったときは、そのことを標準エラーに 1 行で記録する (stdout はプロトコルの通信路なので使わない)。
  - 目印は、同じディレクトリに `create_new` で新しい一時ファイルを書き、目印の名前へ rename して置く。そこにシンボリック
    リンクがあっても、たどらずに置き換える。起動時に読むのも通常のファイルだけで、リンクは読まずに消す。
  - 起動したときは、プロセス ID がもう生きていない (`/proc/<pid>` がない) 目印だけを読み、読んだものは消す。自分と同じ
    プロセス ID の目印も、ID が使い回された前のサーバのものとして読む。生きているサーバの目印には触れない。
  - 読んだ目印の URI のそのハッシュのテキストは解析しない。代わりに、文書の先頭 (0:0) に、このテキストの解析が前回は終わらな
    かった (サーバがクラッシュしたか、止められた) ので今は解析しないこと、テキストを編集すればまた解析することを述べる誤りを
    1 つ配信する。クライアントがシャットダウンの待ち時間で解析中のサーバを止めた場合もこう見えるので、クラッシュとは断定しない。
    テキストが変われば、普通に解析する。
  - 目印を消してから起動し直すので、同じテキストで止まるのは、サーバを起動し直すたびに多くて 1 回になる。
- クライアントに書けなくなったら (パイプが閉じた)、終了コード 1 で終わる。

## 7. テスト

- 単体テスト (`crates/cirkalang-lsp`): JSON の読み書き (不正な入力・切り詰め・1 バイトの破壊・深さと大きさの制限)、枠の読み書き
  (欄・大文字小文字・長すぎる行と内容・途中の終わり)、位置の変換 (非 ASCII・行末の種類・範囲外)、URI、ライフサイクルと誤りのコード、
  診断の配信 (UTF-16 の範囲・版・修正で空になる・閉じると空)、範囲つきの変更、誤った通知、切り詰めたソース (1 つのプログラムの
  すべての接頭辞と、両方の構文のテストのプログラムを行ごと・いくつかの位置で切ったもの)、段ごとの検査 (停止性は編集でも保存でも、
  事前条件は保存だけ。検査の誤りで Linter が止まる)、検証の診断の保持 (変更の前のものは残り、後のものは消え、保存で戻る)、
  クラッシュの目印 (止まったサーバの目印は次のサーバが読んで同じテキストを解析せず、変わったテキストを解析する。生きている
  サーバの目印は残す。目印の名前のシンボリックリンクをたどらない。ほかの利用者が使えるディレクトリを使わない。環境変数からの
  ディレクトリの選び方)、壊れたヘッダの後の同期と欄名の全体での `Content-Length` の照合 (`X-Content-Length` を長さにしない・
  コロンの前の空白・ほかの欄の値に書いた名前を数えない)。
- 統合テスト (`crates/cirka/tests/lsp_stdio.rs`): `cirka lsp` を起動し、枠付きのメッセージを stdin に送る。`initialize`・誤りのある
  ファイルの `didOpen` と E1101 の範囲 (UTF-16)・修正する `didChange` で診断が空になること・きれいなファイルの `didSave` (実際の
  `cirka lsp` の読み方で完全な検査)・`didClose` で空になること・各配信の `version`・`shutdown` と `exit` の終了コード。
  壊れた入力を混ぜても応答が続き、標準出力がメッセージだけであること。目印は `XDG_RUNTIME_DIR` でテストの作業ディレクトリの下に
  置き、普通に終わったサーバが目印を残さないことも確かめる。
- P2A-S2 の単体テスト (`server.rs` の `tests`、`features.rs`、`index.rs`):
  - hover: 関数の署名と `requires`・`lin`・`erased`・構成子・引数の型と範囲、名前でない位置・行末の先・テキストの先・
    サロゲートの対の中。
  - definition: 関数・構成子・引数・パターンの変数、import したモジュールのファイル (`file:` URI と範囲)。
  - documentSymbol: `data`・trait・impl・関数の木と種類、範囲の中の選択範囲、誤りのある文書。
  - formatting: 全体の置き換えの 1 つの編集、整形済みは `[]`、構文の誤りと legacy は -32803 で `result` なし。
  - codeAction: 未使用の引数の提案が `isPreferred` で、適用すると `_y`、`source.fixAll` が同じ結果、`only`・範囲の絞り込み。
  - 開いていない文書・位置のない `params` は InvalidParams、解析のない文書の答え、能力の申告。
  - 推敲器の記録 (`cirkalang-elab` の `records_the_types_of_binders_on_request`): 記録しても結果と診断が変わらない。
  - 推論した型の `let` の hover、推敲できない文書のソースの署名、ライブラリへの definition、変更の後の要求、コンパイラの提案の
    `quickfix` (`isPreferred` なし)、legacy の codeAction、`extern` の struct の欄、`source.fixAll` を頼んだときだけ計算すること、
    `\r\n` を割らない編集。
- P2A-S2 の統合テスト (`lsp_stdio.rs`): v2 の文書 (`lin`・`erased`・`requires` の hover、別のモジュールへの definition、
  documentSymbol)、legacy の文書 (パッケージの `syntax = "legacy"`)、整形が `cirka fmt` と同じ文字列で構文の誤りは編集なし、
  `source.fixAll` を適用した文書が `cirka lint --fix` の結果と同じ、能力の申告。

## 8. 名前の要求: hover と definition

エディタの要求は、文書の最新の解析 (診断を配信したときに作ったもの) から答える (ADR-205)。解析は文書ごとに 1 つ持ち、
テキストが変わると捨てる。要求のときは、解析の元のテキストが今のテキストと同じことを確かめ、違えば使わない。

- 位置は S1 の変換 (§5) でバイトの位置にする。範囲外・サロゲートの対の間でもパニックしない。
- `params` に `position` (hover・definition) や `range` (codeAction) がなければ InvalidParams。
- 開いていない文書は、5 つの要求のどれでも InvalidParams (`` `uri` is not open ``)。
- 解析のない文書 (§6 のクラッシュの目印で解析を飛ばした) は、hover・definition・documentSymbol が `null`、codeAction が `[]`、
  formatting が RequestFailed。

名前の索引 (`index`、ADR-206) は、解決済みプログラム (`cirkalang-resolve` の `rast`) を歩いて作る。

- 大域の使用は `ExprKind::Global` と構成子の場所、定義は `GlobalInfo` の場所 (構成子は宣言の先頭の名前だけに狭める)。
- 局所変数は解決器が名前の文字列でしか持たないので、解決器と同じ規則で範囲を保ち、使用を束縛に結ぶ。束縛は節の引数・
  ラムダ・`let`・`do` の束縛・`match` の腕・`Pi` の束縛・`data` のパラメータ・`impl` の変数。
- 場所の文字がその名前に読めるものだけを使う。解決器が作った式 (導出された impl の本体) や、結べない使用は答えに入れない:
  誤った場所を答えるより、答えない方がよい。
- 位置が名前の中か、名前の終わりにあれば (カーソルが名前の直後)、その名前。重なれば短い名前。
- 関数の名前は、署名の名前のほかに、各節の頭の名前 (`twice n = …`、legacy の構文) も定義の場所として索引に入る。
  ただし演算子の節は、中置 (`x <+> y = …`) も前置 (`(<+>) x y = …`) も、その頭の演算子は索引に入らない
  (中置は引数で始まり、前置は名前が括弧で囲まれていて、節の頭の文字が名前で始まらないため。署名と使用は入る)。
- 限り: 中置の構成子パターン (`x :: xs` の `::`) と、修飾された構成子パターンの名前は索引に入らない。`let` は順に束縛する
  (解決器と同じで、再帰しない)。

### hover (ADR-207)

結果は `{contents: {kind: "markdown", value}, range}`。`range` は名前の範囲。`value` は `cirka` のコードブロックと、種類の行。

- **大域の名前** (関数・構成子・型・trait・プリミティブ): ```` ```cirka\nname : 型\n``` ```` と `*function* in `Module``。型は推敲済みの
  プログラムの型を、**文書の構文の記法で**印字したもの (`tt::print_term`)。v2 では `lin`・`erased`・`refined(x : A | p)`・
  `{requires p}`、legacy では `1`・`0`・`{x : A | p}`。`ensures` は結果の洗練型として出る。推敲に失敗した文書では、ソースの
  署名の文字 (最大 400 文字)。構成子は宣言から型を作る: 引数の型を `->` でつなぎ、最後にデータ型 (パラメータつき。引数のない
  構成子はデータ型だけ)、`C : T` と書かれていればその `T` (`C a b;` の形かどうかは、型の範囲が構成子の名前から始まるかで決める)。
  trait の辞書・effect・`extern` が作る構成子は宣言がないので、型を作らない (ソースの文字を誤って出さない)。演算子の名前は、どちらの
  記法でも括弧で囲む (`(+)`)。
- **局所変数**: ```` ```cirka\nx : 型\n``` ```` と `*local variable*`。型は推敲器の記録 (推論した型を含む。同じ場所に何度か束縛があれば最後のもの。型が `_` だけのものは使わない。名前が `_` の記録と、型に `<error>` を含む記録は、記録するときに捨てる) で、多重度が 1 か 0 なら
  `lin x : T` (v2)・`1 x : T` (legacy) の形。記録がなければ、書かれた型 (引数なら署名の対応する引数の型、`let` や
  ラムダの注釈)。どちらもなければ `null`。
- `null`: 名前の上でない、名前の索引にない、局所変数の型が分からない。

局所変数の型は、推敲器の opt-in の記録 (`cirkalang_elab::elaborate_recording`) で得る。`Elab::push` が束縛するたびに
(場所・名前・多重度・型の値) を覚え、推敲の後 (メタが解かれてから) 文書の記法で印字する。記録するのは文書のファイルの
束縛だけ (`elaborate_recording` の引数)。ライブラリの束縛は記録しない。既定では記録しない
(`binder_log` が `None`)。記録しても、推敲の結果・診断は変わらない。推敲に失敗したプログラムにも記録がある。

### definition

結果は `Location` (`{uri, range}`) か `null`。

- 大域の名前: その定義の名前の範囲。同じ文書なら文書の URI、import したモジュールならそのファイルの `file:` URI (ライブラリ
  `lib/cirkalang` の中のファイルも)。ファイルが存在しなければ (メモリ上だけのモジュール) `null`。
- 局所変数: その束縛 (同じ文書)。束縛の上でも、その束縛を返す。
- `null`: 名前の上でない、名前の索引にない、定義の場所がない。

## 9. documentSymbol

`DocumentSymbol[]` (階層)。構文木 (`cirkalang-syntax`) から作るので、構文に誤りがあっても読めた所までの記号がある。
`range` は宣言全体 (関数は署名から本体の終わりまで)、`selectionRange` は名前。選択範囲は必ず範囲の中にある。

| 宣言 | 種類 (`SymbolKind`) | 子 |
|------|---------------------|----|
| 関数・プリミティブ・値 (署名と節は 1 つ) | Function (12)。演算子は Operator (25)。trait・impl・effect の中は Method (6) | なし |
| `data` | 構成子がすべて引数なしなら Enum (10)、そうでなければ Struct (23) | 構成子: EnumMember (22) か Constructor (9) |
| `trait` | Interface (11) | メソッド |
| `impl` | Object (19)。名前は `impl ` と頭 (`impl Show Int`) | メソッド |
| `effect` | Interface (11) | 操作 |
| `test "name"` | Function (12) | なし |
| `tests where { … }` | Namespace (3) | その中の宣言 |
| `extern "C" where { … }` | Namespace (3) | 関数 (Function)、型・定数・列挙・struct (Class・Constant・Enum・Struct)、struct の欄 (Field) |

- 構文にフィールド名のあるレコードは `extern` の `struct`・`union` だけ。ほかの `data` の構成子の引数に名前はない。
- 結果の `null`: 解析がない文書 (§8)、構文木がない文書 (`cirka.toml` が読めず、文書を読めなかった)。`[]`: 宣言のない文書。

## 10. formatting (ADR-208)

`cirkalang-fmt` の `format_v2` を、文書の今のテキストに、文書の構文 (`Project::syntax`: 近くの `cirka.toml`、なければ
`Syntax::DEFAULT`) で走らせる。`cirka fmt` と同じ整形器・同じ構文の選び方。

- 結果: すでに整形されていれば `[]`。そうでなければ、文書全体 (先頭から終わりまで) を置き換える **1 つ**の `TextEdit`。
- 失敗は RequestFailed (-32803) の誤りの応答で、`result` を持たない。**部分の編集は返さない**。短い文を返す:
  - 構文の誤り: `cannot format: <誤りの文> (at 行:列)`。`format_v2` の内部の誤り (印字したものが元と違う) も同じ形。
  - legacy の文書: `the legacy syntax is not formatted; convert it with `cirka fmt --to-v2``。
  - `cirka.toml` が読めない: `cannot format: <その誤り>`。
  - 解析を飛ばした文書 (§6): `cannot format: the analysis of this text did not finish last time`。
- 整形も解析と同じく、クラッシュの目印を前後に置く (§6)。

## 11. codeAction (ADR-209)

`CodeAction[]`。`context.only` があれば、種類が一致する (`source` は `source.fixAll` に一致する) 行動だけを返す。

- **`quickfix`**: 診断のうち、提案 (`Diagnostic::suggestions`) があり、主なラベル (なければ最初のラベル) が要求の範囲に触れる
  (端が接するのも含む) ものごとに 1 つ。リントの警告とコンパイラの提案の両方。
  - `edit.changes[文書の URI]` に、提案の編集を `TextEdit` にしたもの。提案のどれかが文書の外・文字の途中なら、その診断の
    行動は出さない。`diagnostics` にその診断を入れる。`title` は `Fix: <診断の最初の行>`。
  - **`isPreferred: true`** は Linter の安全な修正 (`cirkalang_lint::apply_fixes` が単独で適用でき、結果がまだ構文として読める
    もの) だけ。コンパイラの提案には付けない。
  - 診断は文書の最新の解析のもの。完全な検査の診断 (検証の診断) の提案は出さない (位置が古くなりうる)。
- **`source.fixAll`**: `cirka lint --fix` と同じ結果にする 1 つ。各回で解析し直すので、頼まれたときだけ計算する:
  `context.only` が `source` か `source.fixAll` を指すか、`context.triggerKind` が 1 (Invoked)。エディタはカーソルを動かすたびに
  `only` なしで要求する (`triggerKind` 2) ので、そのときは出さない。安全な修正を適用し、そのテキストを解析し直し、直すものが
  なくなるまで (最大 8 回) 繰り返す。解析のどこかに誤りがあれば出さない (コマンドも書かない)。直すものがなければ出さない。
  編集は変わった範囲だけの 1 つの `TextEdit` (前後の共通の部分は含まない。ただし、どちらの端も `\r\n` の間には置かない)。文書の解析は走らせ直すので、各回のテキストも
  クラッシュの目印を置く (§6)。
- `[]`: 該当する診断がない、解析がない文書、`only` が合わない。
- 限り: 検査 (`check_without_solver`) に誤りがある文書は Linter が走らないので、その文書に `source.fixAll` はない。

## 12. 要求の限りと範囲外

- 範囲外: references・rename・completion・semantic tokens・workspace symbols・signature help・範囲つきの整形・
  差分の同期 (Full だけ)。
- 要求は 1 本のスレッドで順に処理する (§6)。長い要求の取り消し (`$/cancelRequest`) は無視する。
- 名前の索引は要求ごとに解決済みプログラムから作る (キャッシュしない)。
