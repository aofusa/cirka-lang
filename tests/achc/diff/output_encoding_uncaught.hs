-- An uncaught `error` whose message has surrogates (BUG-0062): GHC's top
-- handler writes it with its foreign encoding (`//IGNORE`), which drops
-- them. The surrogates are made by `chr` (BUG-0068).
import Data.Char (chr)

main :: IO ()
main = do
  putStrLn "before"
  error ("a" ++ [chr 0xD800] ++ "b" ++ [chr 0xDC80] ++ "c")
