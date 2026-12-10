-- Surrogates (U+D800–DFFF) in character and string literals, in every
-- escape form (BUG-0068): GHC's `Char` includes them.
main :: IO ()
main = do
  print (fromEnum '\xD800')
  print (fromEnum '\55296', fromEnum '\o157777')
  print (map fromEnum "a\xDC80\&b", map fromEnum "a\xDC80b")
  print '\xDBFF'
  print "x\xDFFFy\57343\&1"
  print (length "\xD800\xDC00")
  print (case "\xD800z" of ('\xD800' : _) -> True; _ -> False)
  print (f '\xDFFF', f 'a', g "\xDFFF", g "a")
  print (words "a\xD800 b", "\xD800" == ['\xD800'])
  where
    f '\xDFFF' = 1 :: Int
    f _ = 2
    g "\xDFFF" = 'y'
    g _ = 'n'
