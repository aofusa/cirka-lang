-- The failed pattern of a do binding in IO that nothing catches
-- (FEAT-0145): `fail` raises GHC 9.4's user error with the location of the
-- pattern, and the top-level handler prints it after the output; exit 1.
main :: IO ()
main = do
  putStrLn "before"
  Just x <- return (Nothing :: Maybe Int)
  print x
