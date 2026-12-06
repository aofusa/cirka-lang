# FEAT-1033: 例外を使うプログラムのコードを小さくする (冷たい経路のインライン化と例外の型ごとのコード)

- 状態: todo
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0145, FEAT-1032
- 設計: [16-performance.md](../../design/16-performance.md), [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.2

## 概要

aCHC のプログラムが `catch` を 1 つ使うと、機械語 (`.text`) がおよそ 2 倍になる (FEAT-0145 の手順 6 の計測)。`main` を
``catch` \e -> putStrLn ("error: " ++ show (e :: SomeException))`` で包んだベンチ (`-O2`):

| ベンチ | `.text` (包まない → 包む) | アンワインドの表 (`.eh_frame` + `.gcc_except_table`) | 命令数 (callgrind) |
|---|---|---|---|
| binary-trees (16) | 117,937 → 235,009 | 2,680 → 28,872 | +1.2% |
| n-body (200000) | 125,665 → 244,081 | 3,000 → 29,316 | +0.9% |
| fannkuch-redux (8) | 155,937 → 282,225 | 3,416 → 34,344 | +2.0% |

時間の増分はアンワインドの様式の費用 (FEAT-1032) の範囲だが、大きさの増分の大半はそれではない。n-body で増えた約 118 KB は、
新しい記号 288 個で約 105 KB、今ある記号の増分 (landing pad など) が約 27 KB。新しい記号の大きいもの:

- `main` のハンドラのサンク 1 つ (`Main.main$init$lam253$lam254$thk255$thk257$thk258`) が 17.9 KB。`"error: " ++ show e` の
  表示の経路がハンドラの中に深くインライン化されている。
- 例外の型ごとの `fromException` のクロージャ (`Cirka.Base.$fException…$f2$clo`) が 1.7 KB ずつ (8 型)。型の名前の比較
  (`cirkaCast`) が型ごとに展開されている。
- 例外の型ごとの `Show` (`$fShow…$f2$clo`・`showl`) が 0.7〜1.2 KB ずつ。メッセージの表 (`cirkaRuntimeException`) がすべての型を参照する。
- 表の補助 `cirkaPrefix` (1.9 KB)・`cirkaCallStack` (1.9 KB)・`cirkaInfix` (0.9 KB)。

## 作業内容

- [ ] ハンドラ・後始末 (`catch` の `h`、`cleanup` の後始末) を冷たい経路として扱い、その中へのインライン化を抑える (Core の
      インライン化の判断に「冷たい」位置を足す。LLVM の `cold` も付ける)
- [ ] 17.9 KB のサンクの原因を確かめる (どの関数がどれだけ展開されたか)
- [ ] 型ごとの `fromException` が共通の比較を呼ぶだけになるようにする (`cirkaCast` を展開しない)
- [ ] 計測して 16-performance.md と bench-report.md に記録する

## 受け入れ条件

- [ ] 上の 3 つのベンチを `catch` で包んだときの `.text` の増分が半分以下になり、命令数が増えない
- [ ] `catch` を使わないプログラムのコードは変わらない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 計測のプログラムとスクリプトは docs/artifacts/feat0145/step6/cost/ (git 管理外)。ホストが混んでいたので時間は測れず、命令数で比べた。
