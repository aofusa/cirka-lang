-- The type key of `Exception` is the compiler's (FEAT-0145, ADR-133): an
-- instance cannot define it although Control.Exception does not export it
-- (E0201, or a type could pass for another), and an instance for a type
-- with arguments is E0625.
import Control.Exception

data Mine = Mine
  deriving Show

instance Exception Mine where
  cirkaExceptionType _ = "Cirka.Base.ErrorCall"

newtype Box a = Box a

instance Show (Box a) where
  show _ = "Box"

instance Exception (Box a)

main :: IO ()
main = throwIO Mine
