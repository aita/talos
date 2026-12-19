// rejected: two default items in a case statement (IEEE 1800-2017 12.5)
module top;
  reg r;
  initial
    case (r)
      default: r = 0;
      1'b1: r = 1;
      default: r = 1;
    endcase
endmodule
