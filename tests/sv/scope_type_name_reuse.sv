// A type name of an outer scope may be redeclared as another kind of name
// in an inner scope (IEEE 1800-2017 3.13, 6.18): as a parameter, port,
// function, task argument, net, variable or instance name. After the
// redeclaration the name denotes the new declaration in that scope.
// iverilog 12 and Verilator 5.020 do not parse a type name redeclared as a value.
typedef logic [7:0] T;
typedef logic [3:0] U;
typedef logic [1:0] V;
module child #(parameter int T = 3) (input int U, output int V);
  assign V = T + U;
endmodule
module top;
  function int U(input int T);
    return T * 2;
  endfunction
  int V;
  child #(.T(10)) T(.U(5), .V(V));
  initial #1 begin
    $display("%0d %0d %0d", V, U(4), T.T);
  end
endmodule
