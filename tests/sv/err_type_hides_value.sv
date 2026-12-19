// rejected: a typedef of a block hides an outer variable of the same name,
// which then cannot be used as a value there (3.13)
module top;
  integer value;
  initial begin : inner
    typedef logic value;
    value = 1;
  end
endmodule
