// Each primitive port is declared once (IEEE 1800-2017 29.3).
primitive buf_p(o, i);
  output o;
  input o;
  input i;
  table
    0 : 0;
    1 : 1;
  endtable
endprimitive
module top;
endmodule
