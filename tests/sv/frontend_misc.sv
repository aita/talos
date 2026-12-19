// Assorted parse gaps: macromodule, real literals with underscores,
// string escapes (\v \f \a \xhh \ddd), `include of a macro-built file
// name, forward union typedefs, rand struct members, `var` in a for
// initialization, parameters declared in blocks and functions.
`define QUOTE(f) `"f`"
typedef union fwd_u;
typedef union packed { logic [7:0] a; logic [7:0] b; } fwd_u;
typedef struct { rand bit i; randc bit [3:0] b; } rs_t;

macromodule top;
  `include `QUOTE(frontend_misc.svh)
  real r;
  string s;
  fwd_u u;
  rs_t rs;
  int acc;

  function automatic int scaled(int x);
    localparam int K = 3;
    parameter M = 2, N = K + M;
    return x * N;
  endfunction

  initial begin
    parameter [3:0] P = 4'b10x1;
    r = 236.123_763_e-12;
    $display("%g %g", r, 1_0.5_0);
    s = "\v\f\a\x41\x4a2\101B";
    for (int i = 0; i < s.len(); i++) $write("%0d ", s[i]);
    $display("");
    u.a = 8'h5a;
    rs.b = 4'd3;
    acc = 0;
    for (var int k = 1, j = 0; k < 4; k++) acc += k;
    $display("%h %0d %0d %0d %b %0d %0d", u.b, rs.b, acc, scaled(2), P, $isunknown(P), INCLUDED);
  end
endmodule
