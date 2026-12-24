-- The aCHC module of the library outputs' test (FEAT-1040,
-- tests/driver.rs): built with `--emit=obj|staticlib|cdylib`, its `main`
-- is an ordinary internal function, and `squares` a CAF in the table that
-- the runtime marks.
squares :: [Int]
squares = map (\x -> x * x) [1 .. 10]

main :: IO ()
main = print (sum squares)
