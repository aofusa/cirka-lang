-- BUG-0344: `seq` of a lazily bound constructor with a strict field, and
-- `$!` of it, before passing it to `f`, a loop that keeps its parameter
-- (it puts it in a list). `h` also takes the constructor, before the
-- `seq`. `g 1` and `g2 2` print 1; `g undefined` stops at `h x`, which
-- evaluates `x` and with it its field, as GHC does. exit code 1
data P = P !Int

h :: P -> Int
h (P k) = if k > 100 then h (P (k - 1)) else k

f :: P -> Int -> Int
f p n = if n <= 0 then length [p] else f p (n - 1)

g :: Int -> Int
g y = let x = P y in h x `seq` (x `seq` f x 1)

g2 :: Int -> Int
g2 y = let x = P y in h x `seq` (f $! x) 2

main :: IO ()
main = do
  print (g 1)
  print (g2 2)
  print (g undefined)
