// rejected: find() without its mandatory with clause (7.12.1)
module top;
  int q[$] = '{1, 2, 3};
  int r[$];
  initial r = q.find();
endmodule
