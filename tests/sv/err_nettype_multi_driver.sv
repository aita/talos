// a net of a nettype without a resolution function cannot have two drivers (6.6.7)
module top;
  nettype real rplain;
  rplain q;
  assign q = 1.0;
  assign q = 2.0;
endmodule
