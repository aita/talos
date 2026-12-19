// inside expressions and case inside in a compiled process: values,
// ranges, wildcard items, unknown operands (IEEE 1800-2017 11.4.13, 12.5.4)
module top;
  reg [7:0] a;
  reg [3:0] n;
  reg r1, r2, r3;
  reg [1:0] k;
  always @(a) begin
    r1 = a inside {1, 3, [10:20], 8'b1111_00??};
    r2 = a inside {n, [n+1:n+2]};
    r3 = !(a inside {[0:4]});
    case (a) inside
      0, 1: k = 0;
      [2:9]: k = 1;
      8'b1x1x_xxxx: k = 2;
      default: k = 3;
    endcase
  end
  initial begin
    n = 5;
    a = 0;
    #1 $display("%0d: %b %b %b %0d", a, r1, r2, r3, k);
    a = 3;
    #1 $display("%0d: %b %b %b %0d", a, r1, r2, r3, k);
    a = 7;
    #1 $display("%0d: %b %b %b %0d", a, r1, r2, r3, k);
    a = 15;
    #1 $display("%0d: %b %b %b %0d", a, r1, r2, r3, k);
    a = 8'hf2;
    #1 $display("%0d: %b %b %b %0d", a, r1, r2, r3, k);
    a = 8'ha5;
    #1 $display("%0d: %b %b %b %0d", a, r1, r2, r3, k);
    a = 8'bxxxx_0000;
    #1 $display("%b: %b %b %b %0d", a, r1, r2, r3, k);
    a = 8'b0000_00x0;
    #1 $display("%b: %b %b %b %0d", a, r1, r2, r3, k);
  end
endmodule
