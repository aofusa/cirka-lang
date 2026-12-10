-- An uncaught exception that the base library shows (the hook of
-- 05-runtime.md §6.5) with surrogates in its text (BUG-0062): GHC's top
-- handler drops them. The surrogates are made by `chr` (BUG-0068).
import Data.Char (chr)

main :: IO ()
main = do
  putStrLn "before"
  ioError (userError ("a" ++ [chr 0xD800] ++ "b" ++ [chr 0xDC80] ++ "c"))
