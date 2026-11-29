# BUG-0007: 導出した Read が演算子のフィールド名と逆引用符の中置構築子を読めない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0119 (互換計測、GHC testsuite の deriving/drvrun004, drvrun018)
- 関連: FEAT-0110, FEAT-0119

## 現象

`deriving Read` したインスタンスで次の入力の `read` が `Prelude.read: no parse` になる (GHC は読める)。

- 演算子名のレコードフィールド: `data Hash = Hash { (#) :: Int }` に対する `"Hash {(#) = 3}"`
- 逆引用符で中置にした構築子: `data Foo = Int `MkFoo` Int` に対する ``"3 `MkFoo` 5"``

## 再現手順

```sh
scripts/compat.sh   # CIRKA_COMPAT_FILTER=deriving/drvrun0
```

## 期待される動作

GHC と同じく読める (Haskell 2010 §11.4)。

## 原因

導出コード (`crates/achc-typeck/src/deriving.rs`) がフィールド名を識別子として `lex` の結果と比べ、
英字の構築子の中置形 (逆引用符) の分岐を生成していない。構文木は構築子が中置形で宣言されたかを持たず、中置かどうかを名前
(演算子か) だけで決めていた。そのため導出した `Show` も GHC と異なっていた (``3 `MkFoo` 5`` を `MkFoo 3 5` と表示し、
前置で宣言した演算子 `(:+:) Int Int` を中置で表示する)。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/derive_infix_forms.hs`: GHC の出力と比べる。演算子のフィールド名、逆引用符の中置構築子
      (結合性の宣言の有無)、前置と中置で宣言した演算子)
- [x] 修正: `ast::ConDecl::infix` に中置形で宣言したかを記録し、導出した `Show`/`Read` はそれで中置を決める (GADT 構文では従来どおり、
      結合性を宣言した演算子)。英字の中置構築子は逆引用符で表示し、`` ` ``・名前・`` ` `` の 3 字句で読む。演算子のフィールド名は
      `(`・名前・`)` で読む

## メモ

- 互換の計測で deriving/drvrun004 と drvrun018 が crash から pass になった (pass 113)。
