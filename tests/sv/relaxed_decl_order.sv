// talos-flags: --relaxed-declaration-order
// --relaxed-declaration-order (iverilog -gno-strict-declaration): names
// declared later in the same scope resolve. Not valid strict SystemVerilog,
// hence the .expect file.
typedef logic [7:0] amb_t;
typedef logic [15:0] req_t;
int outer_v = 1;

module test;
  localparam int A = B + 1;      // a later parameter
  localparam int B = C * 2;      // a later one again
  localparam C = VAL;            // a later enum constant
  localparam int D = $bits(e_t); // a later type

  typedef enum logic [2:0] { VAL = 3, OTHER } e_t;

  req_t req;                     // a type is required: the outer typedef

  initial begin
    #1;
    $display("A=%0d B=%0d C=%0d D=%0d", A, B, C, D);
    $display("bits amb=%0d req=%0d req_t-var=%0d", $bits(amb_t), $bits(req), $bits(req_t));
    $display("outer_v=%0d", outer_v);
  end

  integer amb_t;                 // hides the outer type in $bits(amb_t)
  integer req_t;
  int outer_v = 7;               // hides the $unit variable
endmodule
