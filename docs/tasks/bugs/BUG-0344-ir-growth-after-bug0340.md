# BUG-0344: BUG-0340 の直しの後、参照数と箱のコードで IR が大きくなる (worker/wrapper が箱をほどかない、値を CPS の奥まで運ぶ)

- 状態: done
- 重大度: minor (実行時間を測って遅くなっていれば major に上げる)
- 発見箇所: BUG-0340 (作り直し 2485b0ad の IR の門 52687414127 と、`ir_text` による比較)
- 関連: BUG-0340, BUG-0339, BUG-0343

## 現象

BUG-0340 の作り直し (8662904f) の後、IR の門で大きくなった版がある。数は、正規化した IR の文のバイト数 (`IRHASH` の行の長さ) を、a59d (実行 52610591212、木 7434869f) と 2485b0ad (実行 52687414127) で比べたもの。

| プログラム | release | debug |
|---|---|---|
| `tests/cirkalang/run/v010/net_http_transport.cirka` | 5,898,172 → 5,998,745 (+100,573) | 2,654,853 → 2,662,866 (+8,013) |
| `tests/cirkalang/run/v003/lazy_stream.cirka` | 192,999 → 218,607 (+25,608) | 131,058 → 138,917 (+7,859) |
| `tests/cirkalang/run/v002/vec.cirka` | 404,360 → 411,737 (+7,377) | 264,827 → 268,140 (+3,313) |

v010 の残りの net_http の 6 本 (basic・framing・limits・redirect・request・timeout) も、release で +100,559〜+100,584、debug で +8,012〜+8,104 バイト増えた。IR の門のどの版でも、サンクの数 (`IRTHUNKS`) は増えていない (BUG-0340 のメモ)。

`ir_text` で 3 本の IR の文を両方の木で取って比べた。復号した文は、どれも門の `IRHASH` の長さと FNV-1a 64 に一致した。下の数は、復号した文の中で、`call … @cirka_force(` の行、`define` の行、基本ブロックのラベル (行頭の `drop.live…:` など)、`@cirka_alloc(i64 N)` の呼び出しを数えたもの。関数の名前は、IR の記号から長さの接頭辞 (`_C31` など) を除いて書く。

- 3 本とも、`cirka_force` の呼び出しは増えていない (net_http_transport 338 → 338、vec 10 → 10、lazy_stream は 26 → 22)。関数 (`define`) の数も変わらない (508・57・61)。BUG-0340 の比較の分類では、複製・インライン展開は 0 バイトで、増えたのは参照数の操作 (dup・drop・drop の特殊化) と箱のコードだった。
- **net_http_transport:** 途中の関数が、ポインタを 2 つ多く受け取るか捕捉し、出口ごとにそれを捨てる。
  - `Std.Net.Http.readHead$io$f1$w$w` の引数は 12 → 14 (`…$kx_0_x` は 11 → 13)。`run$io$w$w` と `run$io$w$w$lam60` が作るクロージャは `cirka_alloc(i64 80)` → `(i64 96)`。
  - release のラベルの数: `drop.live` 2828 → 2920、`dup.live` 1043 → 1069、`dspec.uniq` 136 → 152。
- **lazy_stream:** worker の名前から worker/wrapper の 1 回分が消え (`Main.nth$w$w` → `nth$w`、`takeS$w$w` → `takeS$w`、`mapS$w$c$w` → `mapS$w$c`。引数は 3 のまま)、箱を作って worker の中で開ける。
  - `Main.main$init$lam3` の `cirka_alloc(i64 16)` は 6 → 12 か所 (文の全体では 29 → 38)。
  - release のラベルの数: `dspec.uniq` 0 → 13、`alloc.reuse` 5 → 15、`drop.live` 39 → 47、`dup.live` 22 → 29。
- **vec:** Show の worker `Prelude.impl$Show$67$s2$s1$f0$w$w` (引数 3) が `…$f0$w` (引数 2) になり、2 欄の構築子 (24 バイト) を箱のまま受け取る。
  - それを呼ぶ唯一の関数 `Main.main$init$lam1` (呼び出し 4 か所) の `cirka_alloc(i64 24)` が 6 → 10 (文の全体では 21 → 25)。
  - release のラベルの数: `alloc.reuse` 2 → 6、`dspec.uniq` 9 → 10。
- 3 本とも worker/wrapper の `$w` の連なりが短くなった: net_http_transport の `sendAll$io$f1$w$w$w` → `…$f1$w$w`・`receive$io$k$w$w$w` → `…$k$w`、lazy_stream と vec は上のとおり。
- release が debug より大きく増えるのは、release が drop をその場に展開するからである。net_http_transport の 2485b0ad の文で、`cirka_drop` の呼び出しは debug 3024・release 104 で、`drop.live`・`dup.live` のラベルは release にだけある (BUG-0340 の比較では、release の 1 か所が約 320〜1,200 バイト、debug は約 30 バイト)。

## 再現手順

CI の misc の組で `ir_text` を、BUG-0340 の前の木 (7434869f) と後の木で流して比べる。大きなプログラムは BUG-0343 の直し (または診断の枝の commit 3dcbe3aa・f6937678 と同じ形) が要る。

```
ci-shards: misc
ci-filter: --release -- --ignored --test-threads=1 ir_text
ci-cases: v003/lazy_stream.cirka
```

## 期待される動作

BUG-0340 の正しさ (計算する欄の評価を落とさない) を保ったまま、次のようになる。

- worker/wrapper が、a59d と同じだけ箱をほどく。
- 強制の命令にならない `let!` のために、値を運ばない。
- 3 本の IR の大きさが a59d の近くに戻り、サンクは増えない。

## 原因

推定 (Core では確かめていない)。

- 作り直しの後、一部の関数で worker/wrapper が 1 回少なく回る。そのため lazy_stream (尾のサンクを包む `Lazy` の箱) と vec (Show の 2 欄の構築子) では箱がほどかれない。
- net_http_transport では、作り直しが置いた `let! u = x` のうち、`x` が IR では値で強制の命令にならないものが Core に残り、`x` を CPS のラムダの奥の case の場所まで生かす (増えた 2 つのポインタ)。

## 修正

- [x] 3 本の Core を出して、worker/wrapper の回数と残った `let!` の推定を確かめる
- [x] 回帰テストを追加 (IR の形か大きさで、箱をほどくこと・値を運ばないことを確かめる)
- [x] 修正
- [x] lazy_stream の `nth` のループと net_http の実行時間を、直す前と後で測る (遅くなっていれば重大度を major に上げる)

## メモ

- 2026-12-30 現象の節の数は、`docs/artifacts/b340r/irt/` に復号した文 (git の管理外) を Python で数え直したもの。BUG-0340 の比較では、lazy_stream の `nth` の一意の経路の 1 回分は新しい木のほうが短いと IR から読んだ (時間は測っていない)。
- 2026-12-30 レビューの判定: BUG-0340 は main に入れ、大きさを戻す仕事・worker/wrapper の調べ・実行時間の計測はこの票で行う。

- 2026-12-30 修正を fix/p5-b0344 に実装した (設計 docs/artifacts/b344/design-v5.md v5.2、ADR-421、06-ir.md §1.9)。A: MIR の結合の旗を `lazy_judged` に揃えた。B: 結合解析に R1〜R4 を足した。C: 簡約器が結合解析の事実をシードする (`seed_params`)。D: `lost_seeds` と `IRSEEDLOST`。ローカルではビルドしておらず、CI が初めてコンパイルする。必要な CI: `ci-shards: lint,unit,achc-diff,misc,cirkalang-run` (試験 18〜21・24 は achc-diff、試験 17 は misc)、BUG-0113 の試験は `cirkalang-rest` の分割にあるのでそれも足す。統合の前に全体の実行 1 回と、`ci-shards: misc` の IR の門 (`ir_hashes`) を、基準 52691869424 と比べる。未解決: 試験 1・15 は全体の流れでの扱いに頼る。aCHC の形のシードの喪失は FEAT-1057、worker/wrapper・投機・CPR への規則の拡張は FEAT-1056 で扱う。受け入れ条件と状態は CI の確認後に親が更新する。
- 2026-12-30 実装のレビューの指摘を直した (fix/p5-b0344 の上の 3 つのコミット)。S1: 簡約器が newtype の構築子を `cast` にし、`case (cast x N)` を除くと MIR の強制が消えるので、結合解析は newtype の `case` の束縛子・フィールド・R2 の変数を、被検査式が評価済みの変数でなければ数えない (`ww::unforced_newtype_case`、06-ir.md §1.9、試験 `newtype_case_gives_no_seed`)。MIR より弱くなるだけで安全だが、newtype の `case` が最後の Core に残る形では IR が少し変わりうる。C1: cirka-core の tests.rs の `fn optimized` の重複 (E0428) を `optimized_with_stats` に改名した。コミット e682e428 と 248a11a4 は単独ではコンパイルできないままで (履歴は書き換えない)、先端でコンパイルできる。D1: `IRFLOATIN` の `<first>` には、BUG-0344 から結合解析だけの規則の仕事 (`rec_binders` と R1 の歩き) が入るので、IR の門の比べでは `first` が増え `work / first` が下がるのが見込みである (10-testing.md §6.2)。必要な CI は上のメモと同じ。
- 2026-12-30 統合の木 3e75301b (main d7760514 + fix/p5-b0344 881959d3) の結果: 全体の実行 52809461945 は緑 (増えたのは新しい試験の数だけ)。IR の門 52830575011 は b344-ir 52801156832 と行ごとに同じ。基準 52691869424 との比較: `foldl` の写しの 7 組のサンクが 1 → 0、lazy_stream 218,236 → 191,106 バイト、vec 411,737 → 404,360、net_http の 7 本は各 約 −139,000 (release)。`cirka_force` の呼び出し (`ir_text`) は lazy_stream 21 → 21、vec 10 → 10、net_http_transport 338 → 253。IRTHUNKFN の変化は名前の付け替え 28 組と上の 7 組だけ。
- 2026-12-30 レビューの判定: CirkaLang の `IRSEEDLOST` (17 本・96 行・15 組) は、静的な定数でない CAF の大域を渡す呼び出しを作る 3 種類の書き換えによる性能の損だけなので、説明を付けて受け入れる (06-ir.md §1.9)。続きは FEAT-1058。aCHC の IRTHUNKS の増加 (double_rational +19、h2/numeric +29) は、種で小さくなった worker の展開による写しで、実行時に作るサンクの数は同じ。
- 2026-12-31 最終の統合の木 00114621 (main b507283b = BUG-0346 + BUG-0347 の上に 3e75301b を合わせたもの。衝突の解決 2 か所はレビュー済み) の結果: 全体の実行 52890013653 (Windows・macOS を含む) は緑で、b507283b の全体の実行 52888068097 との数の差は、この票の試験 (achc-diff +5、cirkalang.rs +1、ir_hashes +1、cirka_core の単体 +13、cirka_mir の単体 +10) だけ。IR の門 52899773294 (00114621) は、b507283b の門 52883251608 と比べて release −4,695,889 バイト・debug −1,329,692 バイトで、`foldl` の写しの 7 組のサンクが 1 → 0。サンクの数 (IRTHUNKS) の変化は 28 本・+196 で、3e75301b の門 52830575011 の基準 52691869424 に対する変化と同じ。IRSEEDLOST の 96 行は 3e75301b の門と同じ。
- 2026-12-31 実行時間: 統合の木 3e75301b だけでは `bench/lazy-nth` が遅くなった (速さの比較 52836334729、基準 7e3588b7 = main + ベンチ 2 本: 壁時計 1.373、命令数 1.210。`bench/net-http-transport` は壁時計 0.969、命令数 0.997)。原因 (drop の特殊化の消失と、入れ子の欄の再利用の取りこぼし) は BUG-0346・BUG-0347 (major) に分けて直し、先に main に入れた (b507283b)。その上の統合の木 00114621 の速さの比較 52887418375 (基準 b507283b) は印なし: lazy-nth の命令数 4,204,246,894 → 4,211,245,903 (1.0017)、壁時計 1.006。基準の lazy-nth の命令数は 7e3588b7 と同じ。統合した形では遅くならないので、重大度は minor のままにする。
