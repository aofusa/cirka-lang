# BUG-0111: Prelude の `show` (String と List) が、出力の長さの 2 乗の時間を使う

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0306 (D12、392994a の性能の調査。`run/v006/string_views` の入力を大きくしたとき)
- 関連: FEAT-0306

D12 による回帰ではない。D12 の前の c0e4928 にも、main (571d7e5) にもある。

## 現象

`impl Show String` の `show` と、それを使う `print` は、出力の長さの 2 乗に比例する時間を使う。
`impl Show (List a)` の `show` も同じ。`putStrLn` は線形。

計測: ホストで `-O2`、3 回のうち最小。2026-12-14。Intel Core i5-3320M、1.2 GHz、別の負荷あり。

| 1 行の入力 | `putStrLn s` | `print s` (db7d05b) | `print s` (c0e4928) |
|---|---|---|---|
| 15,000 B | 3.4 ms | 36.5 ms | 29.2 ms |
| 30,000 B | 3.5 ms | 95.6 ms | 96.8 ms |
| 60,000 B | 4.0 ms | 390.9 ms | 398.9 ms |
| 120,000 B | 6.9 ms | 1,598.0 ms | 1,767.3 ms |

- 長さが 2 倍になると、時間は約 4 倍になる。
- `CIRKA_STATS=1` で見ると、確保の回数と `max_live` は長さに比例する。30,000 B で allocs=60,006、60,000 B で 120,006。
  時間だけが 2 乗で増えるので、増えているのはコピーの量。
- 単語のリストの `print (map S.length (S.words (toStr s)))` も同じように増える: 5,000 語 30.9 ms、1 万語 63.8 ms、
  2 万語 200.8 ms、4 万語 753.9 ms。
- `run/v006/string_views` は `print` で入力のほぼ全体を `show` する。1 行 30 万バイトで 12.3 秒かかり、
  1,050 万バイトでは 314 秒たっても終わらなかった (止めた)。

## 再現手順

```sh
cat > q_show.cirka <<'EOF'
import Std.IO as IO
main : IO ()
main = do
  line <- IO.getLine
  case line of
    Nothing => putStrLn "no input"
    Just s => print s
EOF
cirka build -O2 -o q_show q_show.cirka
python3 -c "print('a' * 60000)"  | (time ./q_show > /dev/null)
python3 -c "print('a' * 120000)" | (time ./q_show > /dev/null)   # 約 4 倍
```

## 期待される動作

出力の長さに比例する時間。`putStrLn` と同じ桁。

## 原因

`lib/cirkalang/core/Prelude.cirka` (行番号はこのブランチのもの。main では 433・445-447 行):

- `show s = "\"" ++ showChars s 0 ++ "\""` (442 行) が使う `showChars` (480-485 行) は、
  `escapeCodePoint 34 (utf8At s i n) ++ showChars s (i + n)` という右に入れ子の `++` で結果を作る。
- `showElems (x :: xs) = ", " ++ show x ++ showElems xs` (454-456 行) も同じ形。
- `s ++ t = primStrConcat s t` (595 行) は、両辺を新しい文字列にコピーする。右辺は残りの結果の全体なので、
  1 文字 (1 要素) ごとに残りの長さをコピーする。合計 Σ(n − i) = O(n²) バイト。

左辺は小さな新しい文字列なので、一意な左辺へのその場での追記も効かない。再帰は末尾呼び出しではないので、
深さも長さに比例する。スタックの使用量はまだ測っていない。

## 修正

- [ ] 回帰テストを追加する。長い文字列とリストの `show`。時間の上限を決めるか、`bench/` に置く。
- [ ] 修正する。候補:
  - エスケープした後のバイト数を先に数え、`bytes_new` で一度だけ確保して書き込む。`Data.String` の
    `totalLength` / `writeAll` と同じ 2 パス。
  - 左から積む形 (`acc ++ piece`) にして、一意な左辺への追記で償却線形にする。先に、ランタイムの
    `primStrConcat` が容量を持つ追記をするかを確かめる。
  - リストの `show` は、要素の文字列のリストを作ってから `concat` する (`Data.String` の連結と同じ 2 パス)。

## メモ

- D12 の調査では、このバグのため、string_views の拡大した入力を 90 KB (元の 1 行を 3,000 回繰り返したもの) にした。
