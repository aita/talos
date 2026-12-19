// Type parameters restricted to a kind of type (IEEE 1800-2023 6.20.3),
// and a virtual interface type as a module parameter value.
typedef enum bit [2:0] { A0, B0 } E0;
typedef struct packed { logic [3:0] v; } S0;
typedef union packed { logic [5:0] a; logic [5:0] b; } U0;
class C0; bit [7:0] value; endclass
class C1; bit [15:0] value; endclass
interface class IC; pure virtual function int f(); endclass
class CI implements IC; virtual function int f(); return 7; endfunction endclass
interface bus_if; logic [3:0] d; endinterface

module M #(parameter type enum TE = E0, type struct TS = S0,
           parameter type union TU = U0, type class TC = C0,
           parameter type interface class TI = IC);
  TE e;
  TS s;
  TU u;
  TC c;
  initial #1 $display("%0d %0d %0d %0d", $bits(e), $bits(s), $bits(u), $bits(c.value));
endmodule

module V #(parameter type T = int);
  T h;
endmodule

class holder #(type T = int);
  T x;
endclass

module top;
  bus_if b0();
  M m0();
  M #(.TC(C1)) m1();
  V #(virtual bus_if) v0();
  V #(.T(virtual interface bus_if)) v1();
  holder #(virtual bus_if) h;
  initial begin
    m0.c = new;
    m1.c = new;
    h = new;
    h.x = b0;
    v0.h = b0;
    b0.d = 4'd9;
    #2 $display("%0d %0d", h.x.d, v0.h.d);
  end
endmodule
