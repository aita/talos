// a package import only affects the references that follow it
package p;
  parameter value = 2;
  parameter delay = 5;
  reg [31:0] arr[0:1];
endpackage

parameter value = 1;
parameter delay = 3;
reg [31:0] arr[0:0];

module child(input wire [31:0] value, output wire [31:0] result);
  assign result = value;
endmodule

module top;
  localparam before = value;
  wire [31:0] r1, r2;
  integer n1, n2, t1, t2;
  child c1(.value, .result(r1));
  initial begin
    n1 = 0;
    foreach (arr[i]) n1++;
    #delay t1 = $time;
  end
  import p::*;
  localparam after = value;
  child c2(.value, .result(r2));
  initial begin
    n2 = 0;
    foreach (arr[i]) n2++;
    #delay t2 = $time;
  end
  initial begin
    #10;
    $display("%0d %0d %0d %0d %0d %0d %0d %0d", before, after, r1, r2, n1, n2, t1, t2);
  end
endmodule
