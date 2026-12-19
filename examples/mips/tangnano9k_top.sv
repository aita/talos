// Tang Nano 9K wrapper (27 MHz clock).
// - S1 = reset (plus a short power-on reset)
// - UART TX at 115200 8N1 on the BL702 USB-UART: putchar() output of the C programs
// - LEDs (active low): low 5 bits of the last int printed via 0xFFFF0000, led5 = halted
// - program: build/c/hello.{imem,dmem}.hex (run c/build.sh first; paths are relative to examples/mips)
module tangnano9k_top (
  input  logic       clk,
  input  logic       btn_n,
  input  logic       uart_rx,      // unused for now (BL702 -> FPGA)
  output logic       uart_tx,
  output logic [5:0] led_n
);
  logic halted, out_valid, busy; logic [2:0] out_kind; logic [31:0] out_data, instret;
  logic [4:0] shown;
  logic [3:0] por = 4'd0;
  logic rst;
  always_ff @(posedge clk) if (por != 4'hF) por <= por + 4'd1;
  assign rst = !btn_n || por != 4'hF;

  mips_cpu #(.IMEM_WORDS(4096), .DMEM_WORDS(4096),
             .IMEM_FILE("build/c/hello.imem.hex"), .DMEM_FILE("build/c/hello.dmem.hex")) cpu(
    .clk(clk), .rst(rst), .uart_busy(busy), .halted(halted), .out_valid(out_valid), .out_kind(out_kind),
    .out_data(out_data), .instret(instret));
  uart_tx #(.CLKS_PER_BIT(234)) u_tx(.clk(clk), .rst(rst), .start(out_valid && out_kind == 3'd4),
    .data(out_data[7:0]), .tx(uart_tx), .busy(busy));

  always_ff @(posedge clk) if (out_valid && out_kind == 3'd0) shown <= out_data[4:0];
  assign led_n = ~{halted, shown};
endmodule
