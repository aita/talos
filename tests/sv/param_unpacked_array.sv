// Unpacked array parameters (IEEE 1800-2017 6.20.1): defaults from a
// package constant and from a pattern, overrides by array name, pattern
// and positionally, and use in generate and procedural code.
package p;
  typedef struct packed { logic [1:0] mode; logic lock; } cfg_t;
  parameter cfg_t Rst[3] = '{'{2'd1, 1'b0}, '{2'd2, 1'b1}, '{2'd3, 1'b0}};
  parameter int Tab[4] = '{10, 20, 30, 40};
endpackage
module m #(parameter int N = 3, parameter p::cfg_t C[N] = p::Rst, parameter int T[2] = '{7, 8}) ();
  for (genvar i = 0; i < N; i++) begin : g
    localparam p::cfg_t c = C[i];
    initial #1 $display("%m mode=%0d lock=%b", c.mode, c.lock);
  end
  initial #2 $display("%m T=%0d,%0d sum=%0d", T[0], T[1], T[0] + T[1]);
endmodule
module t;
  localparam int L[2] = '{p::Tab[1], p::Tab[3]};
  m u0 ();
  m #(.N(2), .C('{'{2'd0, 1'b1}, '{2'd3, 1'b1}}), .T(L)) u1 ();
  m #(1, '{'{2'd2, 1'b0}}, '{3, 4}) u2 ();
endmodule
