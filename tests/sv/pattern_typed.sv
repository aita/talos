// Typed assignment patterns T'{...} (IEEE 1800-2017 10.9.1, 10.9.2).
// iverilog 12 does not parse typed patterns.
package p;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } ps_t;
endpackage
module top;
  typedef struct { int x; byte y; } s_t;
  typedef int arr_t [3];
  s_t s;
  arr_t a;
  p::ps_t q;
  initial begin
    s = s_t'{x: 5, y: 8'd2};
    a = arr_t'{1, 2, 3};
    q = p::ps_t'{4'h3, 4'hc};
    $display("%0d %0d %0d %0d %0d %h", s.x, s.y, a[0], a[1], a[2], q);
    $display("%0d", $bits(p::ps_t'{default: 0}));
  end
endmodule
