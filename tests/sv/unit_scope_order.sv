// The compilation unit and packages are elaborated in source order:
// a $unit typedef may name a package declared before it. $unit::name,
// pkg::name as a delay and as an event control, and package imports
// among the declarations of a block.
package p1;
  typedef logic [1:0] t_t;
  parameter D = 2;
  event e;
endpackage

typedef p1::t_t alias_t;
parameter integer UNIT_P = 17;

package p2;
  typedef logic [3:0] t_t;
endpackage

module top;
  import p1::t_t;
  integer count = 0;
  always @p1::e count = count + 1;
  initial begin : b
    t_t before;
    alias_t a;
    import p2::t_t;
    t_t after;
    #p1::D;
    -> p1::e;
    #1 $display("%0d %0d %0d %0d %0t %0d", $bits(before), $bits(after), $bits(a), $unit::UNIT_P, $time, count);
  end
endmodule
