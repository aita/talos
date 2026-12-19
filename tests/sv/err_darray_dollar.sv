// rejected: `$` as an index of a dynamic array (IEEE 1800-2017 7.10.1)
module top;
  int a [];
  initial begin
    a = new[2];
    a[$] = 9;
  end
endmodule
