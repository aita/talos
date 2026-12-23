// Tolerance ranges (IEEE 1800-2023 11.4.13), $timeunit, $timeprecision
// (20.4), $stacktrace (20.17) and type(this) (6.23)
`timescale 10ns/1ps
module sub;
  timeunit 1us; timeprecision 1ns;
endmodule
module t;
  sub u();
  int x;
  real r;
  int hits, h2;
  class A;
    int v = 5;
    static type(this) last;
    function type(this) copy();
      type(this) o = new;
      o.v = v + 1;
      last = o;
      return o;
    endfunction
    extern function type(this) me();
  endclass
  function A A::me(); return this; endfunction
  class G #(type T = int);
    T t;
    function type(this) make(T a); make = new; make.t = a; endfunction
  endclass
  class R;
    rand int n;
    rand int p;
    constraint c { n inside {[100 +/- 5]}; p inside {[-200 +%- 10]}; }
  endclass
  function string where_am_i(); return $stacktrace; endfunction
  covergroup cg;
    coverpoint x { bins near = {[50 +/- 2]}; bins rest = default; }
  endgroup
  cg c = new;
  initial begin
    static A a = new;
    static A b = a.copy();
    static G#(string) g = new;
    static R o = new;
    string st;
    g = g.make("str");
    $display("%0d %0d %0d %s", b.v, A::last.v, b.me().copy().v, g.t);
    for (int i = 0; i < 100; i++) begin
      if (i inside {[50 +/- 3]}) hits++;
      if (i inside {[50 +%- 10], 7}) h2++;
    end
    $display("%0d %0d", hits, h2);
    r = 1.05;
    $display("%b %b %b", r inside {[1.0 +/- 0.1]}, r inside {[1.0 +%- 4]}, r inside {[1.0 +%- 6.0]});
    case (102) inside
      [100 +/- 1]: $display("one");
      [100 +/- 2]: $display("two");
    endcase
    // `+` before a unary minus and a division stay what they were
    $display("%0d %0d", 4 + -3, 9 + 8 / 2);
    repeat (200) begin
      void'(o.randomize());
      if (!(o.n inside {[95:105]})) $display("bad n %0d", o.n);
      if (!(o.p inside {[-220:-180]})) $display("bad p %0d", o.p);
    end
    x = 52; c.sample(); x = 53; c.sample();
    $display("cov %0.1f", c.get_coverage());
    $display("%0d %0d %0d %0d %0d", $timeunit, $timeprecision, $timeunit(u), $timeprecision(u), $timeprecision($root));
    st = where_am_i();
    $display("%0d", st.len() > 0);
    $stacktrace;
  end
endmodule
