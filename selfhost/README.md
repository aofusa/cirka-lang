# selfhost: CirkaLang で書いた CirkaLang のコンパイラ

CirkaLang の v2 構文 (v0.1.0) の部分集合で書いたコンパイラ `cirkas` です。設計は
[docs/design/17-selfhost.md](../docs/design/17-selfhost.md)、作業は FEAT-0314〜0318 で進めます。

- Rust のコンパイラ `cirka` (Stage 0) でビルドし、自分自身をコンパイルできるようにする (Stage 1〜3 の固定点) のが目標です。
- 受け付けるのは v2 の部分集合だけです (トレイト・依存型・洗練型・`lin` などはありません)。範囲は設計書の §1 にあります。
- ライブラリは `lib/cirkalang` ではなく `selfhost/lib/` (部分集合で書いた写し) を読みます (設計書の §2)。

## いまの段階

| 段 | 状態 |
|----|------|
| 字句解析 (`lex`) | できた |
| 構文解析 (`parse`) | できた (最初の誤りで止まる) |
| 名前解決 (`resolve`) | できた (最初の誤りで止まる) |
| 型検査 (`check`) | できた (最初の誤りで止まる。`--types` で型を出す) |
| Core・MIR・Perceus (`emit-mir`) | FEAT-0316 |
| LLVM IR・リンク (`emit-ll`・`build`・`run`) | FEAT-0317 |
| ブートストラップ (`bootstrap/build.sh`) | FEAT-0318 |

まだない段のコマンドは、そう伝えて終了コード 2 で終わります。

## 使い方

```sh
cirka build selfhost -o cirkas        # Stage 0 でビルドする
./cirkas lex src/Main.cirka           # トークンを 1 行に 1 つ出す
./cirkas lex --check selfhost/src/*.cirka   # 誤りだけを調べる
./cirkas parse src/Main.cirka         # 構文木を S 式で出す
./cirkas resolve --lib lib src/Main.cirka   # 名前解決した木を出す
./cirkas check --types --lib lib src/Main.cirka   # 型検査して関数と let の型を出す
./cirkas help
```

誤りは `path:line:col: error: message` の形で標準エラーに出し、終了コード 1 で終わります。

## ファイル

| パス | 内容 |
|------|------|
| `src/Main.cirka` | コマンドの解釈と振り分け |
| `src/Lexer.cirka` | 字句解析とトークンの出力 |
| `src/Ast.cirka` | 構文木とその出力 |
| `src/Parser.cirka` | 構文解析 |
| `src/Resolve.cirka` | 名前解決 (モジュールの読み込み・演算子の結合) |
| `src/Types.cirka` | 型の項・単一化・型の表示 |
| `src/Typecheck.cirka` | 型検査 (降ろす段に渡す表を作る) |
| `src/Map.cirka` | 文字列をキーにする平衡木 |
| `src/Diag.cirka` | 診断の形 |
| `src/Text.cirka` | 文字列の部品 |
| `lib/` | セルフホストのライブラリ (`Prelude`・`Data.String`・`Std.*`) と `Prelude.names` |
| `tests/cases/` | テスト (`docs/design/18-apps.md` §1.2 の形式) |
| `tests/inputs/` | テストの入力 (整形と lint の対象外) |
