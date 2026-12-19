// Valid code near the new frontend checks: timing check conditions,
// sequential primitives with `reg` after `output`, `var static` package
// variables with an implicit type, and a call through $unit:: to a
// function declared later.
package p;
  var static z;
  var static logic [3:0] w = 4'h3;
  const static int y = 2;
endpackage

primitive latch_p(q, d, en);
  output q;
  input d, en;
  reg q;
  initial q = 1'b1;
  table
    // d en : q : q+
       ?  0  : ? : - ;
       0  1  : ? : 0 ;
       1  1  : ? : 1 ;
  endtable
endprimitive

module top(input C, D, E, R);
  import p::*;
  reg n;
  wire q;
  reg d = 0, en = 0;
  latch_p l(q, d, en);
  specify
    $setup(D, posedge C &&& (E && R), 10, n);
    $setup(D, posedge C &&& (E === 1'b1), 10, n);
    $hold(posedge C, D &&& (E != 0), 10, n);
    $hold(posedge C, D &&& ~E, 10, n);
  endspecify
  initial begin
    #1 $display("%b %h %0d %b %0d", z, w, y, q, $unit::f());
    d = 0; en = 1;
    #1 $display("%b", q);
  end
endmodule

function int f;
  return 7;
endfunction
