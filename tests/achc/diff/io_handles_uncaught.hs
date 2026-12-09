-- An uncaught error of a file handle (FEAT-0148) ends the program as GHC's:
-- `withFile` names itself and the file, exit code 1.
import System.IO

main :: IO ()
main = do
  putStrLn "opening"
  l <- withFile "/nonexistent/achc/in.txt" ReadMode hGetLine
  putStrLn l
