-- The program's arguments and environment as GHC decodes them (BUG-0061):
-- UTF-8 in GHC's file system encoding, where each byte of a malformed
-- sequence becomes U+DC00 + the byte (`//ROUNDTRIP`). tests/achc.rs
-- (achc_args_roundtrip) runs it with bytes that are not UTF-8.
import System.Environment

main :: IO ()
main = do
  getArgs >>= print . map (map fromEnum)
  lookupEnv "CIRKA_TEST_BYTES" >>= print . fmap (map fromEnum)
