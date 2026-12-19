// A delay that is x/z is zero; a negative delay is a 64-bit two's complement
// unsigned number (IEEE 1800-2017 9.4.1), i.e. practically infinite.
module t;
  reg [3:0] d = 4'bx;
  integer n = -1;
  initial begin #d $display("x delay: %0d", $time); end
  initial begin #n $display("negative delay passed"); end
  initial begin #(-5) $display("negative literal delay passed"); end
  initial #10 begin $display("end %0d", $time); $finish; end
endmodule
