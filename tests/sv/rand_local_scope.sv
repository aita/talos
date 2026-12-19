// local:: in the inline constraints of randomize() with names the caller's
// variable, not the object's member of the same name (18.7.1)
class A;
  rand int x;
  int lim = 1000;
  rand int y;
endclass
function int F(A obj, int x);
  int lim = 3;
  F = obj.randomize() with { x > 0; x < local::x; y > 0; y <= local::lim; };
endfunction
module m;
  A a = new;
  int ok = 1;
  initial begin
    repeat (20) begin
      if (!F(a, 10)) ok = 0;
      if (!(a.x > 0 && a.x < 10 && a.y > 0 && a.y <= 3)) ok = 0;
    end
    $display("ok=%0d", ok);
  end
endmodule
