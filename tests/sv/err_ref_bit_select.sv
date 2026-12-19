// rejected: a bit select passed to a ref argument (13.5.2: only variables,
// class properties, unpacked struct members and unpacked array elements)
module top;
  logic [7:0] v;
  task automatic t(ref logic b);
    b = 1;
  endtask
  initial t(v[0]);
endmodule
