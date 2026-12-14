int add(int a, int b) {
  return a + b;
}

int sub(int a, int b) {
  return a - b;
}

int main() {
  return add(2, 5) == 7 && sub(5, 2) == 3 ? 0 : 1;
}
