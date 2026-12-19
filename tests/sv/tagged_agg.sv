// Tagged unions as package types, struct members, class properties, in
// fixed-size arrays and queues, as function arguments and results, in a
// continuous assignment and always_comb (pattern matching in ?: and case),
// and in a clocked process.
package pk;
  typedef union tagged {
    void Invalid;
    int Valid;
  } VInt;
endpackage
module top;
  import pk::*;
  typedef struct { VInt a; bit [3:0] b; } S;
  class C;
    VInt v;
    VInt arr[2];
    function new(); v = tagged Valid 5; arr[0] = tagged Invalid; arr[1] = tagged Valid 9; endfunction
    function int get(); return v matches tagged Valid .x ? x : -1; endfunction
  endclass
  function automatic VInt inc(VInt x);
    if (x matches tagged Valid .n) return tagged Valid (n + 1);
    return tagged Invalid;
  endfunction
  function automatic int val_or(VInt x, int d);
    case (x) matches
      tagged Valid .n : return n;
      tagged Invalid : return d;
    endcase
  endfunction
  S s;
  VInt va [3];
  VInt q[$];
  C c;
  logic clk = 0;
  VInt r, w;
  int cnt;
  wire [31:0] y = r matches tagged Valid .n ? n * 2 : 32'hdead;
  always_comb cnt = val_or(r, -7);
  always @(posedge clk) w <= inc(r);
  initial begin
    s.a = tagged Valid 3; s.b = 4'hc;
    $display("%p", s);
    va[0] = tagged Invalid; va[1] = tagged Valid 1; va[2] = inc(va[1]);
    $display("%p", va);
    foreach (va[i]) $display("%0d", val_or(va[i], 99));
    c = new;
    $display("%0d %p %p", c.get(), c.v, c.arr[1]);
    c.v = tagged Invalid;
    $display("%0d", c.get());
    q.push_back(tagged Valid 8);
    q.push_back(inc(q[0]));
    $display("%p", q);
    $display("%0d %0d", va[1] == va[2], inc(va[1]) == va[2]);
    r = tagged Invalid;
    #1 $display("y=%h cnt=%0d", y, cnt);
    r = tagged Valid 21;
    #1 $display("y=%h cnt=%0d", y, cnt);
    clk = 1; #1 $display("%p", w);
    clk = 0; r = tagged Invalid; #1 clk = 1; #1 $display("%p", w);
    $display("%s", $typename(s));
    $display("%0d", s.a.Valid);
  end
endmodule
