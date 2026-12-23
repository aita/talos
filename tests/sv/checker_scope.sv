// checkers: scopes, nesting, clocking blocks and strings as arguments,
// instances in generate blocks
package p;
  int cnt;
  checker c(event e, untyped a);
    int loc = 5;
    always_ff @e loc <= loc + 1;
    p: assert property (@e a) else begin
      cnt++;
      $display("%0t %m %0d", $time, loc);
    end
  endchecker
endpackage

checker o(untyped a, event e, string n);
  checker i(untyped z);
    p: assert property (@e z && a) else $display("%0t %m %s", $time, n);
  endchecker
  i x(!a);
endchecker

checker tick(event e);
  t: cover property (@e 1) $display("%0t %m", $time);
endchecker

// a default clocking of the module with the instance does not apply
checker own(event e, untyped a);
  default clocking @e; endclocking
  t: cover property (a ##1 a) $display("%0t %m", $time);
endchecker

module t;
  import p::c;
  bit k, j;
  int cnt = 100;
  logic [1:0] x [2] = '{1, 2};
  clocking cb @(posedge k); endclocking
  default clocking cb;
  c u(posedge k, cnt < 102), v(negedge k, 1);
  o w(x[0][0], posedge k, "hello");
  for (genvar i = 0; i < 2; i++) begin : g
    own c(edge j, x[i][1]);
    if (i == 1) tick t(cb);
  end
  initial begin
    repeat (6) #1 begin
      k = !k;
      cnt++;
      if (k) j = !j;
    end
    #1 $display(p::cnt,, u.loc,, v.loc);
  end
endmodule
