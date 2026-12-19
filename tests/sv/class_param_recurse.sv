// A parameterized class whose method specializes the class with a new
// value each time would need infinitely many specializations: an error,
// not a crash.
class C #(int N = 1);
  function void f();
    C#(N+1) x;
    x = new;
    x.f();
  endfunction
endclass

module top;
  initial begin
    C#(1) c;
    c = new;
    c.f();
  end
endmodule
