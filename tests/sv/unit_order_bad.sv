// A compilation-unit variable must be declared before $unit:: refers to it.
module top;
  initial $display("%0d", $unit::later);
endmodule
integer later;
