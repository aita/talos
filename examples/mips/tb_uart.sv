// UART testbench: runs the CPU (prog.hex / data.hex in the current directory) with a real uart_tx
// (so putchar() has to poll the busy flag), decodes the serial line independently and checks that
// every byte the CPU wrote to the UART data register arrives on the wire, in order, with a valid stop bit.
module tb_uart;
  parameter int CPB = 8;                       // clocks per bit (small, to keep the simulation short)
  logic clk = 0, rst = 1, halted, out_valid, busy, tx;
  logic [2:0] out_kind; logic [31:0] out_data, instret;
  logic [31:0] cycles = 0;
  mips_cpu #(.IMEM_WORDS(16384), .DMEM_WORDS(16384), .IMEM_FILE("prog.hex"), .DMEM_FILE("data.hex")) cpu(
    .clk(clk), .rst(rst), .uart_busy(busy), .halted(halted), .out_valid(out_valid), .out_kind(out_kind),
    .out_data(out_data), .instret(instret));
  uart_tx #(.CLKS_PER_BIT(CPB)) u(.clk(clk), .rst(rst), .start(out_valid && out_kind == 3'd4),
    .data(out_data[7:0]), .tx(tx), .busy(busy));
  always #1 clk = ~clk;
  initial #6 rst = 0;

  logic [7:0] sent [4096];
  int nsent = 0, nrecv = 0, errors = 0, dropped = 0;
  // what the CPU writes
  always @(posedge clk) begin
    cycles <= cycles + 1;
    if (out_valid && out_kind == 3'd4) begin
      if (busy) dropped = dropped + 1;
      sent[nsent] = out_data[7:0];
      nsent = nsent + 1;
    end
  end
  // receiver: wait for a falling edge, then sample in the middle of each bit
  int rx_state = 0, rx_cnt = 0, rx_bit = 0;
  logic [7:0] rx_byte;
  logic tx_prev = 1;
  always @(posedge clk) begin
    if (rst) begin
      rx_state = 0;                            // the line is undefined until uart_tx is reset
    end else if (rx_state == 0) begin
      if (tx_prev && !tx) begin rx_state = 1; rx_cnt = CPB + CPB / 2 - 1; rx_bit = 0; end
    end else if (rx_cnt != 0) begin
      rx_cnt = rx_cnt - 1;
    end else if (rx_bit < 8) begin
      rx_byte[rx_bit] = tx; rx_bit = rx_bit + 1; rx_cnt = CPB - 1;
    end else begin
      if (!tx) begin $display("uart: framing error on byte %0d", nrecv); errors = errors + 1; end
      if (nrecv >= nsent || sent[nrecv] != rx_byte) begin
        $display("uart: byte %0d mismatch: got %02x expected %02x", nrecv, rx_byte, sent[nrecv]);
        errors = errors + 1;
      end
      $write("%c", rx_byte);
      nrecv = nrecv + 1;
      rx_state = 0;
    end
    tx_prev = tx;
  end
  always @(posedge clk) begin
    if (halted && !busy && rx_state == 0) begin
      if (nrecv != nsent || nsent == 0 || dropped != 0) errors = errors + 1;
      $display("uart: sent=%0d received=%0d dropped=%0d errors=%0d cycles=%0d -> %s",
               nsent, nrecv, dropped, errors, cycles, errors == 0 ? "PASS" : "FAIL");
      $finish;
    end
    if (cycles == 5_000_000) begin $display("uart: timeout"); $finish; end
  end
endmodule
