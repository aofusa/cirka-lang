data T where
  C :: Int %Many -> T
  D :: Int %1 -> Bool %0 -> T
