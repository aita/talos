// the replication count of an assignment pattern must be constant
module top;
  int a[4];
  int n = 4;
  initial a = '{n{1}};
endmodule
