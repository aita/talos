// rejected: an object of an abstract (virtual) class (8.21)
module top;
  virtual class V; endclass
  initial begin V v = new; end
endmodule
