{-# LANGUAGE GADTs #-}
-- A typed stack machine (FEAT-0140): an instruction is indexed by the
-- shape of the stack before and after it, so an ill-formed program does not
-- type-check, and `run` needs no run-time checks of the stack. `Seq` hides
-- the middle stack (an existential type), and `compile` translates a typed
-- expression into instructions by polymorphic recursion.
module Main where

data Instr i o where
  Push  :: Int -> Instr s (Int, s)
  PushB :: Bool -> Instr s (Bool, s)
  Add   :: Instr (Int, (Int, s)) (Int, s)
  Sub   :: Instr (Int, (Int, s)) (Int, s)
  Mul   :: Instr (Int, (Int, s)) (Int, s)
  Less  :: Instr (Int, (Int, s)) (Bool, s)
  Not   :: Instr (Bool, s) (Bool, s)
  Dup   :: Instr (a, s) (a, (a, s))
  Swap  :: Instr (a, (b, s)) (b, (a, s))
  Rot   :: Instr (a, (b, (c, s))) (c, (a, (b, s)))
  Pop   :: Instr (a, s) s
  Seq   :: Instr a b -> Instr b c -> Instr a c
  Cond  :: Instr s t -> Instr s t -> Instr (Bool, s) t
  Rep   :: Int -> Instr s s -> Instr s s

run :: Instr i o -> i -> o
run (Push n) s = (n, s)
run (PushB b) s = (b, s)
run Add (x, (y, s)) = (y + x, s)
run Sub (x, (y, s)) = (y - x, s)
run Mul (x, (y, s)) = (y * x, s)
run Less (x, (y, s)) = (y < x, s)
run Not (b, s) = (not b, s)
run Dup (a, s) = (a, (a, s))
run Swap (a, (b, s)) = (b, (a, s))
run Rot (a, (b, (c, s))) = (c, (a, (b, s)))
run Pop (_, s) = s
run (Seq p q) s = run q (run p s)
run (Cond t e) (b, s) = if b then run t s else run e s
run (Rep 0 _) s = s
run (Rep n p) s = run (Rep (n - 1) p) (run p s)

size :: Instr i o -> Int
size (Seq p q) = size p + size q
size (Cond t e) = 1 + size t + size e
size (Rep _ p) = 1 + size p
size _ = 1

render :: Instr i o -> String
render (Push n) = "push " ++ show n
render (PushB b) = "push " ++ show b
render Add = "add"
render Sub = "sub"
render Mul = "mul"
render Less = "less"
render Not = "not"
render Dup = "dup"
render Swap = "swap"
render Rot = "rot"
render Pop = "pop"
render (Seq p q) = render p ++ "; " ++ render q
render (Cond t e) = "cond {" ++ render t ++ "} {" ++ render e ++ "}"
render (Rep n p) = "rep " ++ show n ++ " {" ++ render p ++ "}"

data Expr a where
  Lit   :: Int -> Expr Int
  BoolL :: Bool -> Expr Bool
  Plus  :: Expr Int -> Expr Int -> Expr Int
  Times :: Expr Int -> Expr Int -> Expr Int
  Minus :: Expr Int -> Expr Int -> Expr Int
  Lt    :: Expr Int -> Expr Int -> Expr Bool
  Neg   :: Expr Bool -> Expr Bool
  If    :: Expr Bool -> Expr a -> Expr a -> Expr a

eval :: Expr a -> a
eval (Lit n) = n
eval (BoolL b) = b
eval (Plus x y) = eval x + eval y
eval (Times x y) = eval x * eval y
eval (Minus x y) = eval x - eval y
eval (Lt x y) = eval x < eval y
eval (Neg b) = not (eval b)
eval (If c t e) = if eval c then eval t else eval e

compile :: Expr a -> Instr s (a, s)
compile (Lit n) = Push n
compile (BoolL b) = PushB b
compile (Plus x y) = compile x `Seq` compile y `Seq` Add
compile (Times x y) = compile x `Seq` compile y `Seq` Mul
compile (Minus x y) = compile x `Seq` compile y `Seq` Sub
compile (Lt x y) = compile x `Seq` compile y `Seq` Less
compile (Neg b) = compile b `Seq` Not
compile (If c t e) = compile c `Seq` Cond (compile t) (compile e)

-- n! by a loop over (counter, accumulator).
factorial :: Int -> Instr s (Int, s)
factorial n = Push 1 `Seq` Push n `Seq` Rep n step `Seq` Pop
  where
    step = Dup `Seq` Rot `Seq` Mul `Seq` Swap `Seq` Push 1 `Seq` Sub

-- 1 + 2 + .. + n as a nested expression.
sumTo :: Int -> Expr Int
sumTo 0 = Lit 0
sumTo n = Plus (Lit n) (sumTo (n - 1))

top :: Instr () (a, ()) -> a
top p = fst (run p ())

main :: IO ()
main = do
  let e = If (Lt (Plus (Lit 2) (Lit 3)) (Times (Lit 2) (Lit 3))) (Times (Lit 7) (Lit 6)) (Lit 0)
  print (eval e, top (compile e))
  putStrLn (render (compile e))
  print (size (compile e))
  print (map (top . factorial) [0 .. 10])
  print [top (compile (sumTo n)) | n <- [0, 5, 100]]
  print (top (compile (Neg (Lt (Minus (Lit 3) (Lit 10)) (Lit 0)))))
  print (top (PushB True `Seq` Cond (Push 1) (Push 2)), top (PushB False `Seq` Cond (Push 1) (Push 2)))
  print (top (Push 4 `Seq` Push 9 `Seq` Swap `Seq` Sub))
