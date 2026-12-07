# FEAT-0143: FunctionalDependencies と制約ソルバの改良

- 状態: done
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P1
- 依存: FEAT-0110
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.3、ADR-139

## 概要

MPTC の関数従属による improvement、RankNTypes の完全対応。

## 作業内容

- [x] 関数従属の検査と improvement
- [x] RankNTypes (注釈による検査モードの拡充): `forall` 型どうしの α 同値まで。残りは FEAT-0155

## 受け入れ条件

- [x] mtl 風の型クラスを使う例のテスト
- [x] `Control.Exception` の `mask (\restore -> restore act)` と、ランク 2 の型注釈を持つ関数を `mask` に渡す形が型検査を通る
      (FEAT-0145 の手順 6 で E0601 になった。どちらも `(forall a. IO a -> IO a) -> IO t` の照合で、型の中にメタ変数があると
      一致しない。誤りの文言は同じ型を 2 回表示する)
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- 範囲: 関数従属 (構文・改良・インスタンスの検査)、多引数クラスのスーパークラス、`forall` 型どうしの単一化 (α 同値)。概要の
  「RankNTypes の完全対応」のうち、受け入れ条件の `mask` に要る α 同値だけを入れ、残り (文脈を持つ多相型・具体化・多相型の
  パターン) は FEAT-0155 に分けた。transformers / mtl の部分集合は FEAT-0156 (`tests/achc/diff/mtl_classes.hs` はクラスと変換子を
  プログラムの中で定義する)。
- 構文 (achc-syntax): クラスの頭部の後の `| a -> b, c d -> e` (左辺は空でもよい)。`ClassDecl::fundeps`、表示 `(fundeps (a -> b))`。
  名前解決: 関数従属の変数がクラスの引数でなければ E0201。`FunctionalDependencies`・`UndecidableInstances` の pragma を受け付ける。
- 型検査 (achc-typeck の classes.rs):
  - 関数従属は引数の位置の組。関数従属を持つクラスがなければ (`has_fundeps`) 改良も検査もしない。
  - 改良 (`improve_at`・`improve_pred`・`improve_by`): インスタンス (一方向の一致。決まる側がすでに一致するものは飛ばし、一致で
    決まらない変数は新しいメタ変数)・与えられた制約 (スーパークラスの閉包。存在型のパターンの辞書は後に生じた制約にだけ)・
    要求どうし。束縛のグループの汎化の前 (水準を下げる前)、型シグネチャの検査 (内側の水準)、トップレベル、解決と頭部正規形への
    簡約の各段 (失敗は報告しない) で行う。食い違いは E0601 (制約ごとに 1 度)。
  - インスタンスの検査 (`check_fundeps`): 整合性 (決める側の単一化のもとで決まる側が等しい) と緩い被覆条件 (E0626)。インスタンスの
    文脈の頭部にない変数は従属で決まるものだけ (それ以外は、その変数の位置で E0201)。解決ではそれらを新しいメタ変数にする。
  - インスタンスによる解決の深さを 200 段に限る (E0627。プログラムに 1 度だけ、根の制約を述べ、繰り返し使われたインスタンスを
    示す。型の既定値を選ぶための投機的な簡約では報告しない)。これで BUG-0051 (文脈が頭部より大きいインスタンスで型検査が
    終わらない) を直した。
  - 多引数クラスのスーパークラス: クラスの変数を引数とする制約の列 (それ以外は E0001)。閉包は深さ優先の前順 (1 引数クラスでは
    前の選択子の連鎖と同じ)。循環は E0001 で、循環を閉じる辺だけを除いて続ける (使う側に誤りを重ねない)。前の aCHC は循環を
    黙って受け付けていた (GHC は `UndecidableSuperClasses` なしでは拒む)。
  - クラスの変数の種を構造的に求める (`applied_kind`。`MonadTrans` の `t` が `(* -> *) -> * -> *`。前は `* -> * -> *` で
    Core Lint の ICE)。メソッドが決めない変数は、スーパークラスの制約の引数の位置から求める (`kinds_from_supers`。前は `*` で、
    互換性の計測の tcrun018・tcrun020 が Core Lint の ICE になった)。
  - `forall` 型どうしの単一化 (infer.rs): 束縛変数を共通の新しい剛体変数 (内側の水準) に置き換えて本体を単一化する。
- テスト:
  - 差分 (GHC と同じ出力): `diff/fundeps_classes.hs` (改良の 3 つの源・推論・文脈だけの変数・2 つの引数で決まる型・型レベルの
    算術)、`diff/mtl_classes.hs` (変換子・持ち上げのインスタンス・`MonadTrans`・推論)、`diff/mpt_superclass.hs` (GHC の tcrun016 の
    形)、`diff/rank2_mask.hs` (受け入れ条件の `mask` の 2 つの形)、`diff/superclass_kinds.hs` (スーパークラスだけが決める
    変数の種)。
  - 失敗: `typeck/fail/fundeps.hs` (E0626 の 2 種・E0201・E0001・E0601)、`fundep_param.hs` (E0201)、`superclass_cycle.hs`
    (E0001。使う側に誤りを重ねない)、`instance_loop.hs` (E0627)。構文: `parse/fundeps.hs`。
  - 関数従属を使わないプログラムの期待出力 (型・Core・MIR・LLVM IR のスナップショットと実行結果) は変わらない。
- 互換性 (scripts/compat.sh、GHC のテストスイート): `FunctionalDependencies`・`UndecidableInstances` を受け付けるようになり、
  typecheck の 10 本が `extension` でなくなった (143 → 133)。T1624・tcrun009・tcrun010・tcrun016・tcrun018・tcrun020 が通る
  (pass 114 → 120)。T5913・tcrun030・tcrun032 は解決が同じ制約に戻るインスタンス (GHC の再帰的な辞書) を使い E0627 になる
  (FEAT-0157)。tcrun028 は導出したインスタンスの文脈の誤り (BUG-0054) で E0608 になる (この 4 本で `type` が 7 → 11)。
  tcrun018・tcrun020 は計測で Core Lint の ICE を見つけて直した (メソッドの型に現れず、スーパークラスの制約だけが決めるクラスの
  変数の種が `*` になっていた)。
- 分けたもの: FEAT-0155 (RankNTypes の残り)、FEAT-0156 (transformers / mtl の部分集合と、`(->) r` のインスタンス・クラスの変数で
  ないスーパークラスの引数)、FEAT-0157 (再帰的な辞書)、BUG-0054 (導出したインスタンスの文脈)。ScopedTypeVariables の 2 つの誤り
  (インスタンスの頭部の型変数: BUG-0052、パターンの型注釈: BUG-0053) は別のコミットで直した (どちらも thurston-modular-arith が
  使う。残りは文脈を持つランク 2 の型: FEAT-0155)。

