// A type parameter restricted to unions rejects a struct override
// (IEEE 1800-2023 6.20.3).
typedef struct packed { logic [3:0] v; } S0;
typedef union packed { logic [3:0] a; logic [3:0] b; } U0;

module M #(parameter type union T = U0);
  T x;
endmodule

module top;
  M #(.T(S0)) m();
endmodule
