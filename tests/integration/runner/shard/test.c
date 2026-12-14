// clang-format off
int sum(int a, int b) {
  return a + b;
}

int diff(int a, int b) {
  return a - b;
}

int prod(int a, int b) {
  return a * b;
}

int quot(int a, int b) {
  return a / b;
}

int main() {
  return sum(2, 5) == 7 && diff(7, 5) == 2 && prod(3, 4) == 12 && quot(8, 2) == 4 ? 0 : 1;
}

/*
Together the shards run every mutant exactly once.

RUN: rm -rf %S/Output/shard && mkdir -p %S/Output/shard
RUN: cd %S && env MULL_CONFIG=%S/mull.yml %clang_cc %sysroot %s %pass_mull_ir_frontend -g -grecord-command-line -o %S/Output/shard/test.exe
RUN: cd %S/Output/shard && unset TERM; env MULL_CONFIG=%S/mull.yml %mull_runner --no-cache --reporters SQLite --report-name all test.exe
RUN: cd %S/Output/shard && unset TERM; env MULL_CONFIG=%S/mull.yml %mull_runner --no-cache --shard 0/2 --reporters SQLite --report-name shard-0 test.exe
RUN: cd %S/Output/shard && unset TERM; env MULL_CONFIG=%S/mull.yml %mull_runner --no-cache --shard 1/2 --reporters SQLite --report-name shard-1 test.exe
RUN: cd %S/Output/shard && %sqlite3 all.sqlite "select mutant_id from mutant" | sort > all.txt
RUN: cd %S/Output/shard && (%sqlite3 shard-0.sqlite "select mutant_id from mutant"; %sqlite3 shard-1.sqlite "select mutant_id from mutant") | sort > shards.txt
RUN: cd %S/Output/shard && diff all.txt shards.txt
RUN: cd %S/Output/shard && cat all.txt | %filecheck %s --dump-input=fail --check-prefix=CHECK-ALL
CHECK-ALL: cxx_add_to_sub:
CHECK-ALL-NEXT: cxx_div_to_mul:
CHECK-ALL-NEXT: cxx_mul_to_div:
CHECK-ALL-NEXT: cxx_sub_to_add:

The index must be less than the count.

RUN: cd %S/Output/shard && (%mull_runner --shard 2/2 test.exe 2>&1; test $? = 2) | %filecheck %s --dump-input=fail --check-prefix=CHECK-INVALID
CHECK-INVALID: invalid value '2/2' for '--shard <INDEX/COUNT>': shard index 2 must be less than the shard count 2
*/
