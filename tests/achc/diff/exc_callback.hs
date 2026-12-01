-- opt-levels: 0 2
-- skip-backend: interp
-- An exception of the program's own type thrown in a callback from C
-- (qsort's comparison, FEAT-0145): nothing catches it there, and C frames
-- are not unwound (05-runtime.md §6.3), so the uncaught-exception hook
-- shows it (`showsPrec 0`) and the program ends with 1 where it was
-- thrown, as with GHC: the sorted list is not printed. Every element
-- compared with -1 throws the same value. Native only: the interpreter
-- does not run C callbacks.
import Control.Exception
import Foreign
import Foreign.C

data Negative = Negative CLong deriving Show

instance Exception Negative

type Compare = Ptr CLong -> Ptr CLong -> IO CInt

foreign import ccall "stdlib.h qsort"
  c_qsort :: Ptr CLong -> CSize -> CSize -> FunPtr Compare -> IO ()

foreign import ccall "wrapper" mkCompare :: Compare -> IO (FunPtr Compare)

main :: IO ()
main = do
  putStrLn "start"
  cmp <- mkCompare $ \pa pb -> do
    a <- peek pa
    b <- peek pb
    if a < 0
      then throwIO (Negative a)
      else
        if b < 0
          then throwIO (Negative b)
          else return (fromIntegral (fromEnum (compare a b)) - 1)
  ys <- withArrayLen [3, 1, 2, 5, 4, -1] $ \n p -> do
    c_qsort p (fromIntegral n) 8 cmp
    peekArray n p
  print ys
  putStrLn "not reached"
