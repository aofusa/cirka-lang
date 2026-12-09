-- An uncaught decoding error of standard input (BUG-0061) ends the program
-- as GHC's: the characters before it are written, then the error, exit 1.
main :: IO ()
main = getContents >>= mapM_ putChar
