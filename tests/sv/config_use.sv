// a configuration without a library map: every cell is in library work
// (IEEE 1800-2017 33.4); its words are ordinary identifiers elsewhere
// talos-flags: --top c
module a #(int W = 1, parameter type T = int)(input logic x);
  initial $display("%m %l a W=%0d T=%s", W, $typename(T));
endmodule
module b #(int W = 2, parameter type T = int)(input logic x);
  initial $display("%m %l b W=%0d T=%s", W, $typename(T));
endmodule
module t;
  logic config, design, cell, instance, library, liblist, use;
  a u(cell);
  a #(5) v(design);
  a #(.W(6)) w(use);
  for (genvar i = 0; i < 2; i++) begin : g
    a x(library);
  end
  initial cell = 1;
endmodule
module other;
  initial $display("not reached");
endmodule
config c;
  localparam int N = 4;
  design t;
  instance t.v use b;
  instance t.w use work.b #(.W(N * 2), .T(byte));
  instance t.g[1].x use #(.W(9));
endconfig
