// generic interconnect nets (IEEE 1800-2017 6.6.8) are typeless: they take
// the type of the ports they connect (real, vectors, structs)
// (.expect: iverilog 12 and Verilator 5.020 do not support interconnect.)
typedef struct packed { logic [3:0] a; logic [7:0] b; } pair_t;

module drv(output real o, output logic [7:0] b, output pair_t p, output wire w);
  initial begin o = 2.5; b = 8'hA5; p = '{4'h3, 8'h7E}; #2 o = -1.25; b = 8'h0F; end
  assign w = 1'b1;
endmodule

module rcv(input real i, input logic [7:0] b, input pair_t p, input wire w);
  initial begin
    #1 $display("i=%f b=%h p=%h/%h w=%b", i, b, p.a, p.b, w);
    #2 $display("i=%f b=%h", i, b);
  end
endmodule

module test;
  interconnect n, q, s, t;
  // the receiver first: the type comes from whichever port is connected first
  rcv r(.i(n), .b(q), .p(s), .w(t));
  drv d(.o(n), .b(q), .p(s), .w(t));
endmodule
