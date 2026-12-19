// Clocking blocks in an interface, used through its instance and through
// virtual interfaces: @(vif.cb), vif.cb.x reads, vif.cb.y <= v drives
// (also with ##n and selects), an inout clockvar, modport clocking
`timescale 1ns/1ns
interface bus_if(input logic clk);
  logic [7:0] data;
  logic [7:0] req;
  logic       ack;
  clocking cb @(posedge clk);
    default input #1step output #1;
    input data, ack;
    output req;
    inout io = req;
  endclocking
  modport tb(clocking cb);
endinterface

class driver;
  virtual bus_if vif;
  function new(virtual bus_if v); vif = v; endfunction
  task run();
    repeat (3) begin
      @(vif.cb);
      $display("%0t: drv data=%0d ack=%b", $time, vif.cb.data, vif.cb.ack);
      vif.cb.req <= vif.cb.data + 8'd100;
    end
    vif.cb.req[3:0] <= 4'hf;
    @(vif.cb);
    #2 $display("%0t: req=%h", $time, vif.req);
    vif.cb.io <= ##2 8'h55;
  endtask
endclass

module dut(input logic clk, input logic [7:0] req, output logic ack, output logic [7:0] data);
  initial data = 0;
  always @(posedge clk) begin
    data <= data + 1;
    ack <= req[0];
  end
endmodule

module top;
  logic clk = 0;
  always #5 clk = ~clk;
  bus_if b0(clk);
  bus_if b1(clk);
  dut d(.clk(clk), .req(b0.req), .ack(b0.ack), .data(b0.data));
  driver drv;
  initial begin
    drv = new(b0);
    drv.run();
    @(b0.cb);
    $display("%0t: io=%h", $time, b0.cb.io);
    repeat (3) @(b0.cb) $display("%0t: req=%h io=%h", $time, b0.req, b0.cb.io);
    // the other instance
    drv = new(b1);
    b1.cb.req <= 8'h07;
    @(drv.vif.cb) $display("%0t: b1.req=%h b0.req=%h", $time, b1.req, b0.req);
    #1 $display("%0t: b1.req=%h b0.req=%h", $time, b1.req, b0.req);
    $finish;
  end
  always @(b0.req) $display("%0t: req -> %h", $time, b0.req);
endmodule
