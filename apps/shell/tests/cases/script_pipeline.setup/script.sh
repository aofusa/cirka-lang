# sort the words
echo b a | tr ' ' '\n' | sort > list.txt
cat list.txt | tr a-z A-Z
