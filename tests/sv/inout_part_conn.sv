// An inout port connected to a bit or part-select of a net is the same net
// as the selected bits (IEEE 1800-2017 23.3.3.7): drivers inside and
// outside are resolved together, with strengths, and the other bits of
// the outer net keep their own drivers
module pad(inout pin, input drive, output sense);
  assign pin = drive;
  assign sense = pin;
endmodule

module pair(inout [1:0] pin, input [1:0] drive, output [1:0] sense);
  assign (weak1, weak0) pin = drive;
  assign sense = pin;
endmodule

module test;
  wire [6:3] bus;
  wire [0:3] up;
  reg [3:0] bus_drive, up_drive;
  reg a_drive, b_drive;
  reg [1:0] p_drive;
  wire a_sense, b_sense;
  wire [1:0] p_sense;
  assign bus = bus_drive;
  assign up = up_drive;
  pad a(bus[5], a_drive, a_sense);
  pad b(bus[5], b_drive, b_sense);
  pair p(up[1:2], p_drive, p_sense);
  task show;
    #1 $display("%b %b %b %b %b %v %v", bus, up, a_sense, b_sense, p_sense, up[1], up[2]);
  endtask
  initial begin
    a_drive = 1'bz; b_drive = 1'bz; p_drive = 2'bzz;
    bus_drive = 4'b1100; up_drive = 4'b0011;
    show;
    bus_drive = 4'b0111; up_drive = 4'b1010;
    show;
    bus_drive = 4'b0z11; up_drive = 4'b1zz0; a_drive = 1'b0; p_drive = 2'b10;
    show;
    b_drive = 1'b1; up_drive = 4'b1010;
    show;
    a_drive = 1'bz; p_drive = 2'bzz;
    show;
    b_drive = 1'bz; bus_drive = 4'bzzzz; up_drive = 4'bzzzz;
    show;
  end
endmodule
