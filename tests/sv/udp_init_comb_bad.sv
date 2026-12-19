// Only a sequential primitive (output declared reg) has an initial
// statement (IEEE 1800-2017 29.3, 29.6).
primitive buf_p(o, i);
  output o;
  input i;
  initial o = 1'b0;
  table
    0 : 0;
    1 : 1;
  endtable
endprimitive
module top;
endmodule
