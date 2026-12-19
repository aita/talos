// valid counterparts of the interface class and parameterized class scope
// rules (IEEE 1800-2017 8.25.1, 8.26.6)
module top;
  class C #(int A = 1);
    localparam int B = A + 1;
    static function int twice();
      return C::B * 2;          // unadorned name inside the class
    endfunction
    extern static function int thrice();
  endclass
  function int C::thrice();
    return C::B * 3;            // and in its out-of-block methods
  endfunction

  // the same method prototype from two interface classes (8.26.6.1)
  interface class IA;
    pure virtual function int get();
  endclass
  interface class IB;
    pure virtual function int get();
  endclass
  class D implements IA, IB;
    virtual function int get();
      return 7;
    endfunction
  endclass

  // a parameter inherited twice is redeclared by the subclass (8.26.6.2)
  interface class PA #(type T = logic);
    pure virtual function void put(T a);
  endclass
  interface class PB #(type T = logic);
    pure virtual function T peek();
  endclass
  interface class PC #(type U = int) extends PA #(U), PB #(U);
    typedef U T;
  endclass

  // a diamond with the same specialization (8.26.6.3)
  interface class IBase #(type T = logic);
    pure virtual function void put(T v);
  endclass
  interface class IL extends IBase #(int);
  endclass
  interface class IR extends IBase #(int);
  endclass
  class Q implements IL, IR;
    int last;
    virtual function void put(int v);
      last = v;
    endfunction
  endclass

  initial begin
    D d = new;
    Q q = new;
    IA ia = d;
    IB ib = d;
    q.put(5);
    $display("%0d %0d %0d %0d", C #(3)::B, C#(4)::twice(), C#(1)::thrice(), C#()::B);
    $display("%0d %0d %0d", ia.get(), ib.get(), q.last);
  end
endmodule
