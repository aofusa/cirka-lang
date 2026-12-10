# BUG-0071: -O2 の正格性解析と効果の解析が長い式で二乗の時間になる

- 状態: todo
- 重大度: minor
- 発見箇所: BUG-0070 の計測 (aCHC の `1+…+1` を -O2 でコンパイル)
- 関連: BUG-0070, BUG-0069

## 現象

-O2 の Core の最適化に、長い式の長さの二乗に近い時間がかかる。BUG-0070 の修正の後、aCHC の `print (1+…+1)` (n 項) の
「Core optimizations」は n = 1,000 で 2.7 秒、n = 3,000 で 14.5 秒 (3 倍で 5.3 倍)。メモリは線形 (n = 3,000 で 216 MB)。
共通基盤 (cirka-core) の問題なので、CirkaLang の -O2 にも同じ形で現れる。

## 再現手順

```sh
python3 -c "print('main :: IO ()\nmain = print (' + '+'.join(['1'] * 3000) + ')')" > Chain.hs
achc check -O2 --time-passes Chain.hs
```

## 期待される動作

最適化の時間が式の大きさにほぼ比例する。

## 原因

gdb で止めたスタックの標本 (30 回) の内訳: 正格化 (`strict::strictify`) が半分、効果の解析 (`ww::Effects::eff`・`call`)
を含む float-in・投機が 4 分の 1、単純化が残り。

- `Strictifier::expr` は `let` ごとに本体の正格な変数を `Analysis::expr` で求める。本体は残りの入れ子全体なので、
  入れ子の `let` の列で二乗になる。
- `Strictifier::app` と `Analysis::expr` は呼び出しごとに引数が効果を持つか (`barrier` → `Effects::eff`) を調べる。
  `Effects::eff` は引数の入れ子全体をたどるので、入れ子の呼び出しで二乗になる。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

案: 正格化を下から上への 1 回の走査にし、子の正格な変数の集合と効果の有無を返り値で親に渡す (`Analysis::expr` と
`Effects::eff` の規則を走査の中で組み立てる)。規則を 2 か所に持たないよう、`Analysis` の側を子の結果を受け取る形に
分けて共有する。

## メモ

- 正格化の結果が変わらないことは、`cirka-core` の単体テストと bench の生成コードの差分 (なし) で確かめる。
