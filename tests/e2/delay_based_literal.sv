// a delay value followed by a based literal after white space: `#1 'h5` is
// the delay 1 and the value 'h5, not the sized literal 1'h5
module top;
  reg [7:0] q;
  reg [7:0] r;
  initial begin
    q <= #1 'h5;
    r = #2 'd3;
    #1 $display("%0t %h %h", $time, q, r);
    #2 $display("%0t %h %h", $time, q, r);
    q = 8 'hff;
    $display("%h", q);
  end
endmodule
