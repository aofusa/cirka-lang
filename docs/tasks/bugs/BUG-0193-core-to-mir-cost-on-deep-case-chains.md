# BUG-0193: 深い `case` の鎖や、関数を要素に持つ長いリストで、Core から MIR への変換が 2 乗の仕事をする

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0129 の調査 (コードを読んで見つけた。未計測)
- 関連: BUG-0069, BUG-0129

## 現象

`case` が入れ子になった Core (`else if` を n 段つないだ `if` など) で、`cirka-mir` の `lower.rs` と `cirka-core` の `ww.rs` が
段ごとに深さに比例する仕事をする。読んで見つけた場所:

- `Lowerer::case` は、切り替えのある `case` の選択肢ごとに `Env` を写す (`env.clone()`)。`Env` には外側の段の `case` の
  束縛子と欄の変数が入っているので、k 段目の写しは約 k 要素。`join_case` と `catch` も同じように写す。
- 値の位置の `case` は、合流のブロックに前任があるかを `Function::predecessors()` で調べる。これは関数のすべてのブロックを
  歩くので、段ごとにそれまでのブロックの数の仕事になる。
- `ww::whnf_results` の `RetWalk::ret` も、`case` の選択肢ごとに集合を写す (戻り値が unboxed のタプルの関数だけ)。
- 正格の `let!` の鎖の中で関数 (ラムダ) やサンクを作るとき、`Lowerer::lifted_env` (`lambda_closure`・`thunk` から) が、
  `let_` が外側の段の `h`・`t` を足していった 1 つの `Env` をすべて歩く。要素が関数のリストのリテラル
  (`[\x => x + 1, …]` を 20,000 要素) で、k 段目は約 2k 要素を見る。写すのは `Known` の要素だけなので、時間だけが
  2 乗になる (BUG-0129 の独立レビューで見つけた)。

## 再現手順

`else if` を n 段つないだ `if` (BUG-0069 の計測の入力) を `cirka check --time-passes` で検査し、「Core to MIR」の時間を
n を 2 倍にして比べる。推敲と Core への変換が先に長くかかる (BUG-0069 の「残り」) ので、`cirka-mir` の単体テストで
Core を直接組んで数えるほうが早い。

## 期待される動作

Core から MIR への変換が、式の大きさにほぼ比例する時間とメモリで終わる。

## 原因

上の 3 か所。`Env` の写しは、選択肢の中で変数を `force` したときの書き換え (`whnf` の `env.get_mut`) を外に漏らさない
ためにある。写さずに済ますには、選択肢を出るときに足した束縛と書き換えを戻す記録が要る (BUG-0129 の `CallWalk` と同じ考え)。
`predecessors()` は、合流のブロックへ飛ぶ枝を数えれば済む。

## 修正

- [x] 回帰テストを追加 (深い `case` の鎖と、要素が関数のリストのリテラルの仕事を数えるテスト。BUG-0129 の `lower_program_counted` を使う)
- [x] 修正

## メモ

- BUG-0129 で `Lowerer::work` に `case`・`join_case`・`catch` の `Env` の写しを数えるようにした。
- 修正 (各場所が今どうするか):
  - `Env` は `HashMap` の型の別名から構造体になった。`scope` で取り消しの記録 (undo log) を始め、その間の `insert` と
    書き換え (`update`。`whnf` が `force` した変数と、`letrec` の `Known` の `fvs`) を、キーと前の値の組で記録する。
    `restore` が記録を逆順に戻す。`scope` は入れ子にでき、記録の 1 件は内側の `restore` が 1 回だけ戻す。
  - `Lowerer::case` (切り替えのある選択肢ごと)・`join_case` (枝の全体)・`catch` (ハンドラ) は、写しの代わりに
    `scope` と `restore` で挟む。挟む呼び出し (`emit_alt`・`join_into`・`lazy`) は途中で抜ける道がないので、
    `restore` はいつも通る。戻した件数を `Lowerer::work` に数える。切り替えのない `case` は、前と同じく外へ漏らす。
  - 合流のブロックに前任があるかは、`Fb` が持つブロックごとの入る枝の数で答える。`Fb::term` が終端命令を
    置くたびに、古い終端命令の行き先を引き、新しいものの行き先を足す。`Function::predecessors` と同じ答えになる。
  - `Env` は `Known` のキーの集合 (`BTreeSet`) も持ち、`map` を変える 3 つの道 (`insert`・`update`・`restore`) で
    保つ。`lifted_env` はこの集合だけを歩く。写した先は `HashMap` なので、歩く順序は出力に届かない (前も届いていない)。
  - `ww::RetWalk::ret` は、選択肢ごとに集合を写す代わりに、足した変数を選択肢の後で取り除く (`CallWalk` と同じ)。
    仕事を数え、`whnf_results_counted` が `Lowerer::work` に足す。
- テスト (`crates/cirka-mir/src/tests.rs` の末尾):
  - `case_chains_lower_in_linear_work`: 値の位置の `case` の鎖・`join_case` の鎖・`catch` の鎖を 1,000 段と
    2,000 段で比べ、仕事が 2.2 倍以下。修正の前は約 4 倍 (段 k で約 k 要素を写した)。
  - `function_list_literals_lower_in_linear_work`: 要素が `\x -> x` のリストのリテラル (2,000 と 4,000 要素)。
    正格の形は修正の前に約 4 倍。遅延の形は前から線形で、見張りとして置く。
  - `tuple_returning_case_chains_take_linear_work`: unboxed のタプルを返す `case` の鎖。変換の全体と
    `whnf_results_counted` だけの両方を比べる。
  - `value_case_chain_has_a_join_per_level`: 40 段の鎖で、ブロックの数 (3n + 1)・合流のブロックの数・その引数と前任。
  - `forced_variables_stay_in_their_alternative`: 選択肢の中で `force` した変数は、その選択肢の中では評価済みで、
    合流の後では評価済みでない (`force` が 2 回)。
- テストが出す仕事の数 (CI の実行 51774486002 の unit。深さを 2 倍にすると仕事も 2 倍 = 線形):
  値の `case` の鎖 4005 (深さ 1000) → 8005 (2000)、`join_case` の鎖 12005 → 24005、`catch` の鎖 12023 → 24023、
  ボックスなしの組を返す `case` の鎖 8008 → 16008 (その `whnf_results` は 2001 → 4001)、関数を要素に持つ正格なリストの
  リテラル 22002 (2000 要素) → 44002 (4000)、遅延のもの 69526 → 139075。20000 要素のリストのリテラルは 180002 (70 ms)。
- IR は変わらない: CI の IR の関門で、すべての実行テストの IR のハッシュが基準と一致すること。7981ed36 で、全体の実行
  51774486002 (ハーネス 2967/0/20) と関門 51784798854 (基準と同じ 795 行、`IRHASH-TOTAL 407 6 8637f1e6aed51e2f`)。
  feat/phase2bc に統合した (06477bef。BUG-0200 の `c_long_uses` の 1 行とテストは残る)。
- 2026-12-25 独立レビュー (読み取りだけ): 阻むもの・重いものはなし。MIR が変わる道は見つからなかった (`Env` を非公開の構造体にしたので、
  記録を通らない変更はコンパイルできない。`reached` は `Fb::term` だけが辺を数え、`predecessors()` と同じ答え。`lifted_env` の順は出力に届かない)。
  指摘を受けて、`letrec` の束縛が環境にないときは、前と同じく内部の誤りとして止める (黙って飛ばさない)。`RetWalk` の `is_value` と
  `call` がたどる節は数えていない (どちらも線形なので比は保たれるが、数は下限)。
