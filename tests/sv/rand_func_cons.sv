// a function call in a constraint: its random arguments are solved first,
// then the call is a constant for the other variables (18.5.12)
class F;
  rand int x;
  rand int g, h;
  function int f(int v); return v * 2 + 1; endfunction
  static function int sq(int v); return v * v; endfunction
  constraint c { x inside {[0:9]}; }
  constraint cg { g == f(x); h == sq(x) - g; }
endclass
module t;
  F f = new;
  int ok = 1;
  initial begin
    repeat (30) begin
      if (!f.randomize()) ok = 0;
      if (f.g != 2 * f.x + 1 || f.h != f.x * f.x - f.g) ok = 0;
    end
    $display("ok=%0d", ok);
  end
endmodule
