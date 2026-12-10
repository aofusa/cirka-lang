# FEAT-0305: v0.1.0 構文: 名前解決・推敲・契約・文法の確定 (Phase 1-2)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0303, FEAT-0304
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, [13-verification.md](../../design/13-verification.md), ADR-151

## 概要

v0.1.0 の AI-First 構文 (FEAT-0303) の 2 段目。Phase 1-1 (FEAT-0304) の v2 のパーサの上で、v2 のプログラムの意味に関わる
部分を決めて実装する: 型変数の自動の暗黙束縛をやめる、同じモジュールの後ろの定義を型から参照できるようにする、`requires` を
関数全体の事前条件にする、多引数の `match` の停止性の判定と一時的な組の確保をなくす、§9.1 の未決事項を確定する。
Phase 1-1 のレビュー (Antigravity) の観察事項も扱う。

## 作業内容

- [ ] v2 のモジュールでは、型の中の束縛されていない小文字の名前を暗黙引数にせず E1101 にし、`[implicit a : Type]` を案内する
      (`cirkalang-resolve`)。legacy は従来どおり自動で束縛する。v2 の既存のテスト・題材に `[implicit …]` を明示する
- [ ] 型シグネチャ・洗練型・契約から、同じモジュールの後ろで定義した関数を参照できるようにする (E1121 の緩和、`cirkalang-elab`)。
      本当の循環はエラーにする
- [ ] v2 の `requires (p)` を、すべての仮引数を参照できる関数全体の事前条件にする (仮引数の順序・最後の仮引数を含まない条件・
      仮引数のない関数)。`--contracts=verify` と `--contracts=check` の両方で働き、`off` と証明済みでは実行時のコストがない
- [x] 多引数の `match` (`match (xs, ys) { … }`) の関数が `total` の停止性の判定を通り、最適化後に一時的な組の確保が残らない
- [ ] §9.1 の未決事項を確定する: `fn … do { … }`、`borrow x as a in r { … }` / `borrowIO`、`effect` の操作の名前付きの仮引数、
      宣言のブロックの最後の `;` の省略、`ensures` の書き方。導入しないもの (`f(x, y)` の呼び出し・単一の式の関数・複数の名前の
      束縛子・ブロックコメント) を仕様として書く
- [ ] FEAT-0303 の本文を Phase 1-2 の変更 (名前解決・推敲・契約) に合わせる

## 受け入れ条件

- [ ] `Nat` を `nat` と誤記した v2 のプログラムが暗黙引数にならず、E1101 と `implicit` の案内でエラーになる回帰テスト
- [ ] 型シグネチャ・洗練型・契約から同じモジュールの後ろの関数を参照する v2 のプログラムが E1121 にならず通る回帰テストと、
      本当の循環のエラーのテスト
- [ ] 複数の仮引数にまたがる `requires (lo <= hi)` が `--contracts=verify` (Z3) と `--contracts=check` の両方で期待どおりに働き、
      証明済み・`off` で実行時のコストがない (最適化後の MIR / LLVM IR が契約のない関数と同じ) ことを確かめるテスト
- [x] `vzip` (`match (xs, ys)`) を含む多引数の依存型の関数が `total` を通り、一時的な組の確保が残らないことを確かめるテスト
- [ ] 新しく確定した構文 (`fn … do { … }`・`borrow x as a in r { … }`・名前付きの `effect` の操作の仮引数・宣言のブロックの最後の
      `;` の省略) の単体・スナップショット・実行のテスト
- [ ] Docker の中で `cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・
      `cargo test -p cirkalang-syntax -p cirkalang-resolve -p cirkalang-elab -p cirkalang-check -p cirkalang-lower -p cirka`・
      `cargo test -p cirka-integration --test workspace --test cirkalang` が通る
- [ ] `AGENTS.md` に変更がない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 指示とレビューの結果は `docs/artifacts/agy-handoff/phase1-2-instructions.md` (git 管理外)。
- 多引数の `match` (12-cirkalang.md §9.1 の設計判断 19・20、ADR-153): 原因はパーサではなく推敲器だった。`match (xs, ys)` は
  組 `MkPair xs ys` を `let scrut$` に束縛してその 1 列を照合していたので、変数が精密化されず、停止性の判定は組のフィールドしか
  見なかった (legacy の `case (xs, ys) of` も同じく E0502)。`elab_case` に、相異なる束縛された変数の組で選択肢がどれも同じ長さの
  組のパターンか `_` のとき、節と同じ多列の照合にする経路を加えた (`tuple_scrutinee`)。パーサ・名前解決・`cirkalang-check`・
  Core は変えていない。v2 の `vzip` の TT は legacy の節の版と同一になる。
  - 計測: 変更前は、`vzip` だけのプログラム (調査の `vzip_v2_nt` と、節で書いた `vzip_legacy_nt`) の -O0 の差が MIR 70 行・
    LLVM IR 2184 行 (`scrut$` の組の確保とその case)、-O1・-O2 では最適化 (既知の構築子への case) が組を消して同一だった。
    `match_tuple.cirka` は変更前はコンパイルできない (E1230・E1200・E0502)。変更後は `match_tuple.cirka` と節で書いた版
    (`match_tuple_clauses.cirka`) の MIR と LLVM IR が -O0 でも -O2 でも同一 (`cirkalang_tuple_matches_are_clauses`)。
  - 決めたこと: 組全体を名前で受ける選択肢 (`p => …`) があれば `match` 全体を組の経路にする。変数でない成分を含む組も組の経路の
    まま (-O1 以上では組が消える)。欠けた場合は組で示す (`(Red, Green)`。成分の外側の括弧を省き、演算子の構築子は `_ :: _`)。
    E0502・E1230 の案内の文言 (節の言い方) は Phase 1-3 で見直す。`match` (`case`) の E1230 の案内には、節の E1230 にある
    「`partial` と宣言する」案内がない。設計判断 20 で `partial` な関数の `match` も `panic` するので、v2 では (節がないので)
    その案内が要るが、案内の文言とあわせて Phase 1-3 で直す (legacy の `fail/type/do_pattern_missing.stderr` も変わる)。
  - `partial` な関数の `match` (`case`) の欠けた場合は節と同じく `panic` する (未決事項 3 とあわせて確定。設計判断 20)。
    ただし型と消去される値の中は E1230 のまま: `let 0` の値は実行時と同じ多重度で検査する (`self.erased` で区別する) ので、
    多重度だけを見ると `panic` を置いてしまい、その `panic` は E0507 の検査 (`erased_uses`) にも載らない (調査の案からの補正)。
  - 推論する `match` の結果のメタ変数から外す (マスク) のと、ゴールのメタ変数から外す (`prune_refined`) のは、選択肢が分解する
    (変数と `_` 以外のパターンを書く) 組の変数だけ。単一の変数の場合にその変数を外すのと同じ扱い。初めはすべての組の変数を外して
    いたので、`_` だけで受ける変数に依存する型 (`vsum (match (b, n) { (True, _) => v; _ => v; })` の暗黙引数、注釈のない
    `let`、`pure` の引数) が E1200・E1210 になり、組の経路で通った legacy のプログラムも壊れた (レビューの指摘で修正。
    `tuple_match_keeps_unsplit_variables`、`run/v010/match_tuple_infer.cirka`)。
  - 互換性 (v0.1.0 の CHANGELOG の互換性のない変更に載せる): 分解する組の変数は単一の変数への `match` と同じく精密化される
    ので、期待する型がまだ分からない `case (x, y) of` の型は分解する変数に依存できない (BUG-0022 と同じ制限)。組の経路では
    変数を精密化しなかったので、それで通った legacy のプログラム (`vsum (case (n, m) of (Z, _) => v; _ => v)`) が E1200 に
    なる。型の注釈で直る (`tuple_match_types_follow_single_matches`)。ほかは緩和 (E0502・E1230・E1200 が消え、ありえない
    選択肢は W1231)。
  - 見つけて直した既存の問題 (レビューの指摘): ほかの列の添字の単一化ですでに精密化した列を、値の分からない変数として分解して
    いた。`match (xs, n)` (`xs : Vect n a`) と、先頭の節が添字を変数で受ける節 (`vlen n VNil = 0; vlen (S k) (VCons _ xt) = …`。
    節では以前から) で、ありえない組み合わせ (`(VNil, S _)`) が欠けた場合 (E1230) になり、分解で作るフィールドが既知の値と
    無関係になって E1200 になった。添字の単一化で値を得た変数を `Cxt::refined` に覚え、`split_con` はその値の構築子と合わない
    構築子の選択肢を作らず、合う構築子のフィールドを値の引数に精密化する (フィールドは実行時の値を持つので case は残る)。
    `split_lit` は既知のリテラルと合う行だけを残し、照合を作らない。値が構築子の形でないときは従来どおり。spec-v0.0.1.md §4.5
    の依存パターンマッチの規則 (両方が構築子なら引数ごとに単一化し、構築子が異なれば到達不能) どおりなので、仕様は変えない。
    以前はありえない組み合わせの節も書く必要があったので、書いていた legacy のプログラムでは、その節が W1231 (到達しない節)
    になる (リポジトリのテスト・ライブラリ・ベンチには該当なし)。消去される変数の分解は、列の順序によらず E0304 のまま
    (`refined_columns_are_matched_knowing_their_value`、`run/v010/match_tuple_order.cirka`、`run/v010/match_tuple_case.cirka`
    の `vlen`・`vlenC`)。
  - 見つけて直した既存の問題: 照合する列が `Nat` のとき、ほかの列のリテラルのパターンまで `Nat` の構築子にしていた
    (`f : Nat -> Int -> Int; f 0 0 = 1` も `case (n, i) of (0, 0) => …` も E1200)。照合する列のパターンだけを変換する
    (`nat_literals_stay_in_their_column`)。
  - テストの `-- syntax:` の見出しを `cirkalang_type_errors` と `cirkalang_verify` でも読む (`compile_case`。`cirkalang_run` と共通)。
  - テスト: `run/v010/match_tuple.cirka` (v2: `vzip`・3 変数・依存する列・入れ子・`maxComm` の証明) と節の版、
    `run/v010/match_tuple_case.cirka` (legacy の `case (x, y) of`: `_` の選択肢・引数を入れ替える再帰・証明・`_` だけで受ける
    変数に依存する型・添字が後の列・ラムダ・`partial`)、`run/v010/match_tuple_infer.cirka` と `run/v010/match_tuple_order.cirka`
    (v2)、`fail/type/match_tuple_missing.cirka`、`verify/pass/measure_tuple.cirka` (Z3。ホストにはないので Docker で確かめる)、
    `cirkalang-elab` と `cirkalang-check` の単体テスト。
