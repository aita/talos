// 8N1 UART transmitter. start is accepted only while !busy; busy stays high from the start bit
// through the end of the stop bit. CLKS_PER_BIT = f_clk / baud (27 MHz / 115200 ~= 234).
module uart_tx #(
  parameter int CLKS_PER_BIT = 234
) (
  input  logic       clk,
  input  logic       rst,
  input  logic       start,
  input  logic [7:0] data,
  output logic       tx,
  output logic       busy
);
  logic [8:0]  shreg;     // data bits then the stop bit, LSB first
  logic [3:0]  nleft;     // bits still to send after the current one
  logic [15:0] cnt;       // clocks left in the current bit
  always_ff @(posedge clk) begin
    if (rst) begin
      tx <= 1'b1; busy <= 1'b0; nleft <= 4'd0; cnt <= 16'd0;
    end else if (!busy) begin
      tx <= 1'b1;
      if (start) begin
        busy <= 1'b1; tx <= 1'b0;                       // start bit
        shreg <= {1'b1, data}; nleft <= 4'd9; cnt <= CLKS_PER_BIT - 1;
      end
    end else if (cnt != 16'd0) begin
      cnt <= cnt - 16'd1;
    end else if (nleft != 4'd0) begin
      tx <= shreg[0]; shreg <= {1'b1, shreg[8:1]};
      nleft <= nleft - 4'd1; cnt <= CLKS_PER_BIT - 1;
    end else begin
      busy <= 1'b0;                                      // stop bit finished
    end
  end
endmodule
