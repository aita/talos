// A net declaration assignment may refer hierarchically to an instance
// declared later in the module (constant and variable indices into an
// initialized unpacked array, a real array, a vector)
module holder;
  logic [3:0] arr [0:1] = '{4'h6, 4'h7};
  real r [0:1] = '{1.5, 2.5};
  logic [7:0] s = 8'h3c;
endmodule

module test;
  integer i = 1;
  wire [3:0] from_h0 = h.arr[0];
  wire [3:0] from_hv = h.arr[i];
  wire real from_hr = h.r[i];
  wire [7:0] from_s = h.s;
  holder h();
  initial begin
    #1 $display("%h %h %f %h", from_h0, from_hv, from_hr, from_s);
    i = 0;
    #1 $display("%h %h %f %h", from_h0, from_hv, from_hr, from_s);
  end
endmodule
