// rejected: map without a with clause (IEEE 1800-2023 7.12.5)
module t;
  int a[3], q[$];
  initial q = a.map();
  initial ;
endmodule
