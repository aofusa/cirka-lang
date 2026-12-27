# BUG-0281: Stage 0 (`cirka`) は、セルフホストを `-O2` でビルドするのに約 500 秒かかる

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0318 の計測 (CI run 51873878534、`bootstrap/measure.sh`、2026-12-26)
- 関連: FEAT-0318, BUG-0255, FEAT-0317

## 現象

リリースビルドの `cirka` で `selfhost/` (約 2 万行の部分集合のプログラム) を `-O2` で実行ファイルまでビルドすると、hyperfine の 3 回で
490〜505 秒 (中央値 503.7 秒、ほぼすべてがユーザー時間、1 スレッド) かかる。同じ入力を Stage 1 (`cirkas`、最適化なし) は 6.0 秒でビルドする。
共通のテスト 24 本は Stage 0 の `-O2` で合わせて 7.0 秒なので、遅いのは大きいプログラム (大きい関数・多くの関数) のときだけである。

テストの判定役は共有の Stage 1 を `-O2` でビルドし、1 つのコマンドの上限は 600 秒 (`tests/selfhost.rs` の `COMMAND_LIMIT`) である。
CI の apps の段は通っているが、上限との差が小さく、遅いランナーでは打ち切りで落ちうる。

## 再現手順

```sh
cargo build --release -p cirka
time target/release/cirka build -O2 --runtime=release --build-dir=_build/b0281 -o _build/b0281/cirkas selfhost   # bootstrap/build.sh の stage0-builds-stage1
```

## 期待される動作

ビルドの時間はプログラムの大きさにほぼ比例し、セルフホストの `-O2` のビルドは数十秒の範囲に収まる。

## 原因

段ごとの時間 (メモ) では、MIR 検証器が時間の 3 分の 2 を占め、LLVM とリンク、Core の最適化が続く。

- **MIR 検証器** (unit 1): 状態 (定義した変数と所有の数の `BTreeMap`) を、ブロックを訪れるたび・`switch` の腕ごとに写し、
  合流では表の全体を比べ、例外の位置では全体を走査していた。仕事はブロックの数 × 経路上の変数の数で、関数の大きさの 2 乗になる。
  `ToMir.globalRes$w` (Perceus の後に 117,260 命令・98,873 ブロック・149,181 変数) のような大きい関数で数百秒かかる。
  `switch` ごとに `Function::predecessors` (関数全体) を計算し、腕ごとに行き先を数え直していたのも、大きさの 2 乗の仕事だった。
- **関数の大きさ** (unit 2): `-O2` の MIR は `-O0` の約 8 倍 (319,635 命令と 41,313 命令) になる。Core の単純化器の case-of-case が、
  文字列のリテラルとの比較の連鎖を複製する。

## 修正

- [x] 段ごとの時間を測る
- [x] 回帰テストを追加 (大きいプログラムのビルドの時間の上限)
  - `tests/selfhost.rs` の `STAGE1_BUILD_LIMIT` (300 秒): Stage 0 がセルフホスト (試験がビルドする最大のプログラム) をビルドする時間の
    上限。修正前の 460〜500 秒で落ち、修正後は CI の apps の段で 85〜100 秒。
  - 原因ごとの試験: MIR 検証器は `verifier_is_about_linear_on_a_large_function` (下の修正の項)。Core は
    `case_of_case_copies_of_string_tests_are_bounded`・`case_of_case_copies_of_conjunctions_are_bounded` (16 個の文字列の比較・
    16 個の `&&` の連鎖で、結果の大きさが入力の 6 倍 + 2 × `CASE_COPY_BUDGET` 以下) と、複製の数え方の単体試験
    (`case_copies_follow_renamed_bodies`・`lifted_loops_keep_room_for_small_copies`・`room_keeps_the_budget_for_own_copies` など)、
    実行の試験 `tests/cirkalang/run/v010/string_match_chain.cirka`。
- [x] 修正
  - [x] MIR 検証器をほぼ線形にする (unit 1、ADR-355・356、06-ir.md §2.3.1)。所有の数の表を永続的な Patricia trie にし、
    写すのを O(1)、合流を違う部分だけにし、`owned_at` と漏れの検査は所有している変数だけを訪れる。未定義の使用の診断の
    情報 (`partial`) は、それを見つけたときの 2 回目の走査でだけ追う。`switch` の行き先と前任は関数ごとに 1 回数える。
    結果は変えない: 以前の検証器をテストだけの参照 (`crates/cirka-mir/src/verify/reference.rs`) として残し、このクレートの
    テストで検証するすべてのモジュールで診断と `owned_at` の一致を求める。回帰テストは、`ToMir.globalRes$w` に似せた
    144,001 命令・99,001 ブロック・135,002 変数の関数で 20 秒以内 (デバッグビルド、`verifier_is_about_linear_on_a_large_function`)。
  - [x] Core の単純化器のコードの増加を抑える (unit 2、ADR-358〜360、06-ir.md §1.3)。case-of-case の複製を、束縛ごとに、
    パイプライン全体で 1 つの許容量で数える。どの経路も (選ぶ枝の数 − 1) × 大きさを払う (以前は `known` の経路だけが 1 歩ごとの
    予算 240 を払い、`small` の経路は払わなかったので、文字列の比較の連鎖が深さの 2 乗ではなく 2 の深さ乗の数に複製された)。
    worker/wrapper・状態の札・CPR が分けた束縛は元の束縛の残りを引き継ぎ (名前でなくパスで判定)、ほかの新しい束縛 (特殊化・
    λ 持ち上げ・展開) は写しとして引き継ぐ。部屋は max(許容量の残り, `CASE_COPY_BUDGET` − 自分の複製の数)。増え方の上限は、
    元の束縛から生まれる束縛 1 つにつき約 2 × 大きさ + 2 × `CASE_COPY_BUDGET` で、線形。

## メモ

- 段ごとの時間 (CI run 52022482872、診断用の一時的な計測): Stage 0 (リリースビルドの `cirka`) で
  `cirka build -O2 --runtime=release selfhost`。
  - `-O0` は全体で 3.4 秒。
  - `-O2` は 457 秒。内訳は MIR 検証器 308.9 秒、LLVM とリンク 87.4 秒、Core の最適化 52.7 秒、Perceus 5.4 秒。ほかの段はそれぞれ 2 秒未満。
  - `-O2` の LLVM IR は 128 MB・2,842 関数。大きいのは `ToMir.globalRes$w` (880,020 行)・`main` (315,151 行)・
    `Parser.atom` (176,521 行)・`Parser.declBody` (156,028 行)。
- MIR の大きさ (CI run 52024527263、2 回目の診断): Stage 0 の `-O2` のビルドの Perceus の後。
  - モジュール全体で 1,853 関数・319,635 命令 (`-O0` では 41,313 命令)。
  - `ToMir.globalRes$w`: 117,260 命令・98,873 ブロック・149,181 変数。`main`: 27,515 命令・9,833 ブロック・23,208 変数。
    `Parser.atom`: 14,725 命令・5,433 ブロック・12,461 変数。`Parser.declBody`: 11,573 命令・4,426 ブロック・11,082 変数。
    `ToMir.headRes`: 5,840 命令・1,107 ブロック・3,808 変数。
  - 最も大きい関数はほぼ 1 命令に 1 ブロックで、変数が命令より多い (ブロックの引数が多い)。
  - この回の MIR 検証器は 266.4 秒 (1 回目は 308.9 秒)。
  - コードの増加は Core の単純化器の case-of-case が文字列のリテラルとの比較の連鎖に働くことから来る (unit 2)。

- 修正のあとの計測 (CI run 52035884846、505062a0、`bootstrap/measure.sh`): Stage 0 の `-O2` のセルフホストのビルドは中央値 69.2 秒
  (修正前 503.7 秒)。Stage 1 は 4.5 秒、Stage 2 は 5.3 秒。`bootstrap/build.sh` は固定点に達する。
- apps の段の共有の Stage 1 のビルド: 修正前 461.0 秒 → unit 1 だけ 180.4 秒 (run 52026888271) → unit 2 だけ 83.8 秒
  (run 52031312025) → 両方 98.7 秒 (run 52033620556)。
- 修正のあとの段ごとの時間 (CI run 52038808828、00d3f270 に診断用の計測だけを足した一時的なもの): `-O2` は 91.4 秒 (この回の
  ランナー)。内訳は LLVM とリンク 66.6 秒、Core の最適化 21.8 秒、Perceus 1.0 秒、MIR 検証器 0.1 秒 (修正前 308.9 秒)。
  - Core の大きさ: 最初の単純化の後 524,468 節 (修正前 1,532,222)、不要な大域を除いた後 274,494 節 (同 760,981)。
  - `-O2` の MIR は 144,955 命令 (修正前 319,635、`-O0` は 41,313)。最大の関数は `main` の 6,862 命令 (修正前は
    `ToMir.globalRes$w` の 117,260 命令)。
  - `-O2` の LLVM IR は 66.5 MB・2,538 関数 (修正前 128 MB)。残りの時間の大半は LLVM で、大きいのは `Parser.atom`・`main`・
    `Parser.declBody` (各 7〜8 万行) と、一意性の検査が作る `ToMir.exprTo$c$slow`・`$c$u`・`$c$slow$u` の写し (各約 4 万行)。
- IR の比較 (run 52035884846 の `ir_hashes`、Phase 3 の最終 68862e6a と比べて): 800 件のうち 598 が同じ、200 が変わり、2 が増える
  (`string_match_chain`)。減るものはない。変わったのはすべて aCHC のプログラム (bench の 10・`tests/achc/diff` の 59・
  `tests/achc/run` の 36 と、それぞれの debug 版) で、CirkaLang のプログラムは変わらない。97 が小さくなり (最大 −614 KB、
  `output_encoding.hs`)、103 が大きくなる (最大 +5.9 KB、`adt_enum_bounded.hs`)。合わせて 263.9 MB → 252.2 MB (−4.4%)。
- 速さ (同じ run の ci-bench、基準 main 7d9bbee6): 実行時間の比の幾何平均 0.997 (最悪 1.021)、命令数の比の幾何平均 1.0017。
  印は `session.cirka-direct` の `Ir slow` (1.053) だけで、その LLVM IR は基準と同じなので BUG-0205 の揺れ。IR が変わった aCHC の
  題材 10 本の命令数の差は +12 (起動の部分。`fannkuch-redux.achc-plain` だけ −5,030) で、熱い部分は変わらない。
- 試験: run 52033620556 (505062a0、全体) は、unit の 1 件 (試験の前提の誤り。1dd1ddbe で直した) を除いて通る。
  run 52037459351 (9230b5a4、lint と unit) と run 52038510152 (00d3f270、lint と apps) は通る。505062a0 から 00d3f270 までの差は
  試験と文書だけ。
- 見つけた別の不具合: BUG-0284 (λ 持ち上げの名前が worker の名前と重なる)。
