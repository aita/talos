// $unit declaration order (IEEE 1800-2017 3.12.1, 23.8): a compilation-unit
// data object declared after a module in the source is not visible in it by
// its simple name; there the name is an upward hierarchical reference to an
// instance, a parameter or a variable declared earlier binds as usual.
// (.expect: iverilog 12 binds before_obj in child to the instance, not to
// the $unit object declared before child; its master branch agrees here.)
class C;
  int v;
  function new(int x); v = x; endfunction
  function int value(); return v; endfunction
  task set(output int r); r = v + 1; endtask
endclass

C before_obj = new(11);
int before_var = 5;
parameter int P_BEFORE = 7;

module holder #(parameter int K = 0);
  int x = K;
  function int value(); return 100 + K; endfunction
  task set(output int r); r = 200 + K; endtask
endmodule

module child;
  int a, b, c, d;
  initial begin
    #1;
    a = before_obj.value();
    before_obj.set(b);
    c = after_obj.value();
    after_obj.set(d);
    $display("child: %0d %0d %0d %0d x=%0d before_var=%0d P_BEFORE=%0d", a, b, c, d, after_obj.x, before_var, P_BEFORE);
  end
endmodule

module test;
  holder #(1) before_obj();
  holder #(2) after_obj();
  child u();
  initial begin
    #2;
    // test itself also precedes the later declarations
    $display("test: %0d %0d", after_obj.value(), after_obj.x);
  end
endmodule

C after_obj = new(33);

// a module after the declarations sees them
module late;
  int y;
  initial begin
    #3 $display("late module: %0d", after_obj.value());
  end
endmodule
